//! The rows of the panels that list rows (settings, statistics, picture information, phone remote), made by the core in
//! the interface language, and the change of the settings a choice makes. The panel that shows them is
//! [`crate::panel_bridge::PanelBridge`].

use std::sync::Arc;

use lanterna_core::engine::player::PlaybackStatistics;
use lanterna_core::panels::settings::{self as core, ModelFacts, SettingsFacts};
use lanterna_core::panels::statistics;
use lanterna_core::speech::model_policy::Placement;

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
    CastAutoSearch,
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
pub(crate) fn settings_core_rows(
    settings: Settings,
    hardware: HardwareState,
    speech_bytes: u64,
) -> Vec<core::Row> {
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
    core::settings_rows(&settings.into_core(), &facts, &by_id)
}

/// The settings after option `index` of `row` was chosen; `None` when that changes nothing, also for a button.
#[uniffi::export]
pub fn settings_after_choice(settings: Settings, row: RowId, index: u32) -> Option<Settings> {
    let mut settings = settings.into_core();
    let index = index as usize;
    core::apply_change(&mut settings, core::Change { row, index }).then(|| settings.into())
}

/// What the Statistics panel shows about the loaded file: the readings of the player, which the panel words itself.
#[derive(Debug, uniffi::Object)]
pub struct StatisticsReading {
    stats: PlaybackStatistics,
}

impl StatisticsReading {
    pub(crate) fn new(stats: PlaybackStatistics) -> Arc<Self> {
        Arc::new(Self { stats })
    }

    /// The rows of the Statistics panel: dashes before the first reading and while another file loads.
    pub(crate) fn rows(reading: Option<&Self>) -> Vec<core::Row> {
        statistics::statistics_rows(reading.map(|r| &r.stats), &by_id)
    }
}

#[uniffi::export]
impl StatisticsReading {
    /// The source as the player knows it (an address with all its parts), to match a reading to the file on screen.
    /// Never shown or copied: the rows have their own.
    pub fn source(&self) -> String {
        self.stats.source.clone()
    }
}

#[cfg(test)]
mod tests;
