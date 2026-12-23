//! The rows of the panels that list rows (settings, statistics, picture information, phone remote), made by the core in
//! the interface language, and the change of the settings a choice makes. The panel itself, its geometry and its
//! keyboard are Swift's.

use lanterna_core::panels::settings::{self as core, ModelFacts, SettingsFacts};
use lanterna_core::panels::{image_info, remote, statistics};
use lanterna_core::speech::model_policy::Placement;

use crate::address::InfoRow;
use crate::settings::Settings;
use crate::speech::models::Why;
use crate::speech::translate::reason_text;
use crate::speech_ctl::{HardwareState, ModelAvailability};
use crate::strings::by_id;

/// The rows the panels can list. The definition repeats the core's; the compiler checks that the two are the same.
type RowId = core::RowId;

#[uniffi::remote(Enum)]
pub enum RowId {
    AudioLanguage,
    SubtitleLanguage,
    SubtitleMode,
    RememberPosition,
    HardwareDecoding,
    WindowSize,
    SeekStep,
    VolumeStep,
    AutoUpdate,
    UiLanguage,
    CastQuality,
    SubtitleSize,
    SubtitleBackground,
    RememberRecent,
    ClearerDialogue,
    SpeechModel,
    SpeechSpace,
    SaveSubtitles,
    SlideshowInterval,
    UpdateCheck,
    TranslateAuto,
    TranslationModel,
    GraphicsCard,
    ProcessorCheck,
    AudioPassthrough,
    StatisticsCopy,
    StatisticsSource,
    StatisticsContainer,
    StatisticsVideoCodec,
    StatisticsAudioCodec,
    StatisticsResolution,
    StatisticsFps,
    StatisticsHdr,
    StatisticsDolbyVision,
    StatisticsBitrate,
    StatisticsHwdec,
    StatisticsDecoderDropped,
    StatisticsOutputDropped,
    StatisticsAvSync,
    StatisticsAudioOutput,
    ImageInfoName,
    ImageInfoFormat,
    ImageInfoSize,
    ImageInfoFileSize,
    ImageInfoFrames,
    ImageInfoTaken,
    ImageInfoCamera,
    ImageInfoLens,
    ImageInfoExposure,
    ImageInfoFocal,
    ImageInfoLocation,
    ImageInfoTriangles,
    ImageInfoVertices,
    ImageInfoParts,
    ImageInfoTextures,
    ImageInfoMissingFiles,
    ImageInfoPoints,
    SkipIntro,
    AutoNextEpisode,
    RemoteQr,
    RemoteStop,
    RemoteAddress,
    RemoteCode,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PanelControl {
    /// Previous and next arrows around the current value (long lists).
    Stepper {
        options: Vec<String>,
        selected: u32,
    },
    /// All choices side by side (short lists).
    Segmented {
        options: Vec<String>,
        selected: u32,
        /// The choices that cannot be made now, by position; empty when all can.
        disabled: Vec<bool>,
        /// The saved choice when it differs from the one shown: choosing the shown one is then a change too.
        stored: Option<u32>,
    },
    Toggle {
        on: bool,
    },
    /// A value with a button that does something.
    Action {
        value: String,
        button: String,
        enabled: bool,
    },
    /// A value that only informs.
    Info {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PanelRow {
    pub id: RowId,
    pub label: String,
    pub hint: Option<String>,
    /// Text that depends on the moment, one or more lines, in the place of the hint.
    pub detail: Option<String>,
    pub control: PanelControl,
}

impl From<core::Row> for PanelRow {
    fn from(row: core::Row) -> Self {
        let position = |i: usize| i as u32;
        let control = match row.control {
            core::Control::Stepper { options, selected } => PanelControl::Stepper {
                options,
                selected: position(selected),
            },
            core::Control::Segmented {
                options,
                selected,
                disabled,
                stored,
            } => PanelControl::Segmented {
                options,
                selected: position(selected),
                disabled,
                stored: stored.map(position),
            },
            core::Control::Switch { on } => PanelControl::Toggle { on },
            core::Control::Action {
                value,
                button,
                enabled,
            } => PanelControl::Action {
                value,
                button: button.to_owned(),
                enabled,
            },
            core::Control::Info { value } => PanelControl::Info { value },
        };
        PanelRow {
            id: row.id,
            label: row.label.to_owned(),
            hint: row.hint.map(str::to_owned),
            detail: row.detail,
            control,
        }
    }
}

fn exported(rows: Vec<core::Row>) -> Vec<PanelRow> {
    rows.into_iter().map(Into::into).collect()
}

impl ModelAvailability {
    fn placed(self) -> Result<Placement, String> {
        match self {
            ModelAvailability::Available => Ok(Placement::Gpu),
            ModelAvailability::NoAppleChip => Err(reason_text(Why::NoAppleChip)),
            ModelAvailability::NeedsMemory { ram_gib } => {
                Err(reason_text(Why::NeedsMemory { ram_gib }))
            }
        }
    }
}

/// The rows of the settings on the Mac `hardware`; `speech_bytes` is what the speech models use on the disk.
#[uniffi::export]
pub fn settings_rows(
    settings: Settings,
    hardware: HardwareState,
    speech_bytes: u64,
) -> Vec<PanelRow> {
    let (light, accurate) = (hardware.light.placed(), hardware.accurate.placed());
    let card = if hardware.has_gpu {
        &*hardware.chip
    } else {
        ""
    };
    let models = ModelFacts {
        graphics_card: core::graphics_card(card, u64::from(hardware.memory_gb), &by_id),
        accurate_speech: hardware.speech_accurate_fits,
        light: light.is_ok(),
        accurate: accurate.is_ok(),
        translation_detail: Some(core::translation_detail(
            light,
            accurate,
            hardware.accurate_may_slow_down,
            &by_id,
        )),
        // The translation never runs on the processor here.
        processor_check: None,
    };
    let facts = SettingsFacts {
        speech_bytes,
        models: &models,
        updates: None,
        saves_beside_videos: true,
    };
    exported(core::settings_rows(&settings.into_core(), &facts, &by_id))
}

/// The settings after option `index` of `row` was chosen; `None` when that changes nothing, also for a button.
#[uniffi::export]
pub fn settings_after_choice(settings: Settings, row: RowId, index: u32) -> Option<Settings> {
    let mut settings = settings.into_core();
    let index = index as usize;
    core::apply_change(&mut settings, core::Change { row, index }).then(|| settings.into())
}

/// What the Statistics panel shows about the loaded file.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StatisticsReading {
    /// The source as the player knows it (an address with all its parts), to match a reading to the file on screen.
    /// Never shown or copied: the rows have their own.
    pub source: String,
    pub rows: Vec<PanelRow>,
}

impl From<lanterna_core::engine::player::PlaybackStatistics> for StatisticsReading {
    fn from(stats: lanterna_core::engine::player::PlaybackStatistics) -> Self {
        StatisticsReading {
            rows: exported(statistics::statistics_rows(Some(&stats), &by_id)),
            source: stats.source,
        }
    }
}

/// The rows of the Statistics panel before the first reading and while another file loads: a dash for each fact.
#[uniffi::export]
pub fn empty_statistics_rows() -> Vec<PanelRow> {
    exported(statistics::statistics_rows(None, &by_id))
}

/// The rows of the information panel of a picture.
#[uniffi::export]
pub fn image_info_rows(facts: Vec<InfoRow>) -> Vec<PanelRow> {
    let facts: Vec<_> = facts.into_iter().map(Into::into).collect();
    exported(image_info::image_info_rows(&facts, &by_id))
}

/// The rows of the phone remote panel: `clients` are the addresses of the connected phones.
#[uniffi::export]
pub fn phone_remote_rows(address: String, code: String, clients: Vec<String>) -> Vec<PanelRow> {
    exported(remote::remote_rows(&address, &code, &clients, &by_id))
}

#[cfg(test)]
mod tests;
