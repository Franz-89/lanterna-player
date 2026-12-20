//! Technical statistics in the shared glass overlay. Property reads run on the engine worker.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use lanterna_core::engine::player::PlaybackStatistics;

use crate::app::{App, TIMER_STATISTICS};
use crate::controls::osd::Osd;
use crate::draw::SettingsUi;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::{Control, Row, RowId, SettingsPanel};
use crate::platform::clipboard;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;

impl App {
    pub(crate) fn toggle_statistics(&mut self) {
        if self.statistics_poll.is_some() {
            self.close_settings();
        } else if self.has_media && !self.win.is_pip() && self.ui.is_some() {
            self.show_overlay(OverlayKind::Statistics, |app| {
                app.statistics_poll = Some(Arc::new(AtomicBool::new(true)));
                app.with_ui(|ui| {
                    let height = ui.settings_rect_px().h / ui.scale;
                    let mut panel = SettingsPanel::new(statistics_rows(None), height);
                    panel.title = Key::StatisticsTitle;
                    ui.replace_overlay(|_, t| SettingsUi::bare(panel, t))
                });
                app.poll_statistics();
                // SAFETY: timer for this live main window, removed when the overlay closes.
                unsafe { SetTimer(Some(app.hwnd), TIMER_STATISTICS, 1000, None) };
            });
        }
    }

    pub(crate) fn stop_statistics_poll(&mut self) {
        if let Some(poll) = self.statistics_poll.take() {
            poll.store(false, Ordering::Relaxed);
            // SAFETY: kills the timer we installed on this window.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_STATISTICS) };
        }
    }

    pub(crate) fn poll_statistics(&mut self) {
        let Some(poll) = self.statistics_poll.clone().filter(|_| !self.shutting_down) else {
            return;
        };
        let events = Arc::clone(&self.events);
        self.engine.run_keyed("statistics", move |player| {
            if poll.load(Ordering::Relaxed) {
                let snapshot = player.statistics()?.map(Box::new);
                events.push(CoreEvent::Statistics(Arc::clone(&poll), snapshot));
            }
            Ok(())
        });
    }

    pub(crate) fn on_statistics(
        &mut self,
        poll: &Arc<AtomicBool>,
        stats: Option<&PlaybackStatistics>,
    ) {
        if self
            .statistics_poll
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, poll))
        {
            let current = stats.filter(|s| self.info.as_ref().is_some_and(|i| i.path == s.source));
            let rows = statistics_rows(current);
            if let Some(model) = self.settings_model()
                && model.rows != rows
            {
                model.set_rows(rows);
                self.dirty_settings = true;
            }
        }
    }

    pub(crate) fn copy_statistics(&mut self) {
        let Some(panel) = self.settings_model() else {
            return;
        };
        let mut report = strings::text(Key::StatisticsTitle).to_owned();
        report.push_str("\r\n");
        for row in &panel.rows {
            if let Control::Info { value } = &row.control {
                let _ = write!(report, "{}: {}\r\n", row.label, value);
            }
        }
        match clipboard::write(self.hwnd, &report) {
            Ok(()) => self.osd(Key::StatisticsCopied),
            Err(e) => {
                log::warn!("cannot copy statistics: {e}");
                self.osd(Osd::error(Key::StatisticsCopyFailed));
            }
        }
    }
}

fn statistics_rows(stats: Option<&PlaybackStatistics>) -> Vec<Row> {
    let get = |read: fn(&PlaybackStatistics) -> Option<String>| stats.and_then(read);
    let bitrate = |value: Option<f64>| {
        value.map_or_else(|| "\u{2014}".into(), |n| format!("{:.0} kb/s", n / 1000.0))
    };
    let yes_no = |value| {
        strings::text(if value {
            Key::SettingYes
        } else {
            Key::SettingNo
        })
    };
    let row = |id, label, value: Option<String>| Row {
        id,
        label: strings::text(label),
        hint: None,
        detail: None,
        control: Control::Info {
            value: value.unwrap_or_else(|| "\u{2014}".into()),
        },
    };
    vec![
        Row {
            id: RowId::StatisticsCopy,
            label: strings::text(Key::StatisticsReport),
            hint: None,
            detail: None,
            control: Control::Action {
                value: String::new(),
                button: strings::text(Key::StatisticsCopy),
                enabled: stats.is_some(),
            },
        },
        row(
            RowId::StatisticsSource,
            Key::StatisticsSource,
            get(|s| Some(s.source_label())),
        ),
        row(
            RowId::StatisticsContainer,
            Key::StatisticsContainer,
            get(|s| s.container.clone()),
        ),
        row(
            RowId::StatisticsVideoCodec,
            Key::StatisticsVideoCodec,
            get(|s| s.video_codec.clone()),
        ),
        row(
            RowId::StatisticsAudioCodec,
            Key::StatisticsAudioCodec,
            get(|s| s.audio_codec.clone()),
        ),
        row(
            RowId::StatisticsResolution,
            Key::StatisticsResolution,
            get(|s| s.resolution.map(|(w, h)| format!("{w} \u{00d7} {h}"))),
        ),
        row(
            RowId::StatisticsFps,
            Key::StatisticsFps,
            get(|s| s.fps.map(|v| format!("{v:.3} fps"))),
        ),
        row(
            RowId::StatisticsHdr,
            Key::StatisticsHdr,
            stats.and_then(|s| {
                s.hdr
                    .map(|hdr| match s.transfer.as_deref().filter(|_| hdr) {
                        Some(transfer) => format!("{} ({transfer})", yes_no(hdr)),
                        None => yes_no(hdr).to_owned(),
                    })
            }),
        ),
        row(
            RowId::StatisticsDolbyVision,
            Key::StatisticsDolbyVision,
            stats.and_then(|s| {
                s.dolby_vision.map(|dv| {
                    s.dolby_vision_profile.map_or_else(
                        || yes_no(dv).to_owned(),
                        |p| format!("{} (P{p})", yes_no(dv)),
                    )
                })
            }),
        ),
        row(
            RowId::StatisticsBitrate,
            Key::StatisticsBitrate,
            stats.map(|s| {
                format!(
                    "{} / {}",
                    bitrate(s.video_bitrate),
                    bitrate(s.audio_bitrate)
                )
            }),
        ),
        row(
            RowId::StatisticsHwdec,
            Key::StatisticsHwdec,
            get(|s| {
                s.hardware_decoder.as_ref().map(|driver| {
                    if driver == "no" {
                        strings::text(Key::StatisticsSoftware).to_owned()
                    } else {
                        driver.clone()
                    }
                })
            }),
        ),
        row(
            RowId::StatisticsDecoderDropped,
            Key::StatisticsDecoderDropped,
            get(|s| s.decoder_dropped_frames.map(|n| n.to_string())),
        ),
        row(
            RowId::StatisticsOutputDropped,
            Key::StatisticsOutputDropped,
            get(|s| s.output_dropped_frames.map(|n| n.to_string())),
        ),
        row(
            RowId::StatisticsAvSync,
            Key::StatisticsAvSync,
            get(|s| s.av_sync_seconds.map(|n| format!("{:+.1} ms", n * 1000.0))),
        ),
        row(
            RowId::StatisticsAudioOutput,
            Key::StatisticsAudioOutput,
            get(|s| s.audio_output.clone()),
        ),
    ]
}
