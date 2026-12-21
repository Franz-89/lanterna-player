//! The statistics panel: technical facts about the open file in the glass panel of the settings
//! (read-only rows and a copy button, like windows/src/panels/statistics.rs). The values are read
//! on the player's queue once a second while the panel is open, and never otherwise.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::engine::player::PlaybackStatistics;

use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::panels::panel::Panel;
use crate::panels::settings::{Control, PanelKind, Row, RowId, SettingsPanel};

/// How often the values are read while the panel is open.
const REFRESH: Duration = Duration::from_secs(1);

/// The refresh of an open statistics panel: its timer, and the flag that cancels a read still in
/// the player's queue when the panel goes.
pub(crate) struct Poll {
    pub(crate) token: Arc<AtomicBool>,
    timer: glib::SourceId,
}

const DASH: &str = "\u{2014}";

fn bitrate(value: Option<f64>) -> String {
    value.map_or_else(|| DASH.into(), |n| format!("{:.0} kb/s", n / 1000.0))
}

fn yes_no(value: bool) -> &'static str {
    if value {
        i18n::setting_yes()
    } else {
        i18n::setting_no()
    }
}

/// The rows of the panel, in the order of the Windows panel: the copy button, then one read-only
/// row per fact. Without a snapshot every fact is a dash and the button is off.
pub fn statistics_rows(stats: Option<&PlaybackStatistics>) -> Vec<Row> {
    let get = |read: fn(&PlaybackStatistics) -> Option<String>| stats.and_then(read);
    let row = |id, label: Key, value: Option<String>| Row {
        id,
        label: i18n::text(label),
        hint: None,
        detail: None,
        disabled: Vec::new(),
        control: Control::Info {
            value: value.unwrap_or_else(|| DASH.into()),
        },
    };
    vec![
        Row {
            id: RowId::StatisticsCopy,
            label: i18n::text(Key::StatisticsReport),
            hint: None,
            detail: None,
            disabled: vec![stats.is_none()],
            control: Control::Action {
                value: String::new(),
                button: i18n::text(Key::StatisticsCopy),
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
                        i18n::text(Key::StatisticsSoftware).to_owned()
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

/// The report the copy button puts on the clipboard: the title, then one `label: value` line per
/// fact, as shown (so the source never carries credentials or a query).
pub fn report(rows: &[Row]) -> String {
    let mut report = i18n::text(Key::StatisticsTitle).to_owned();
    report.push('\n');
    for row in rows {
        if let Control::Info { value } = &row.control {
            report.push_str(&format!("{}: {}\n", row.label, value));
        }
    }
    report
}

/// Whether a snapshot read for the load that began at `read_for` belongs to the open file, the
/// one that began at `open`. Compared by load, not by path: the same file opened again is
/// another load.
pub fn snapshot_is_current(read_for: Option<Instant>, open: Option<Instant>) -> bool {
    read_for.is_some() && read_for == open
}

impl Inner {
    /// Whether the statistics panel is the one in the side slot.
    pub(crate) fn statistics_showing(&self) -> bool {
        self.panel_open()
            && self.layer.read(
                |m| matches!(&m.panel, Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics),
            )
    }

    /// Ctrl+I and Video ▸ Statistics: opens the panel for the open file, or closes it.
    pub(crate) fn toggle_statistics(self: &Rc<Self>) {
        if self.statistics_showing() {
            self.close_panel();
        } else if self.s.borrow().wanted && !crate::pip::is_pip() {
            self.open_statistics();
        }
    }

    fn open_statistics(self: &Rc<Self>) {
        self.show_panel(|height| {
            Panel::Settings(SettingsPanel::statistics(statistics_rows(None), height))
        });
        // Placed by `show_panel`, which has just stopped any earlier refresh.
        let token = Arc::new(AtomicBool::new(true));
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local(REFRESH, {
            let token = Arc::clone(&token);
            move || {
                let Some(inner) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                // The panel went without telling the refresh: the timer ends with it.
                if !token.load(Ordering::Relaxed) {
                    return glib::ControlFlow::Break;
                }
                inner.controller.request_statistics(Arc::clone(&token));
                glib::ControlFlow::Continue
            }
        });
        self.s.borrow_mut().statistics_poll = Some(Poll {
            token: Arc::clone(&token),
            timer,
        });
        self.controller.request_statistics(token);
    }

    /// Ends the refresh: no timer runs and a read still queued is skipped.
    pub(crate) fn stop_statistics_poll(&self) {
        let poll = self.s.borrow_mut().statistics_poll.take();
        if let Some(poll) = poll {
            poll.token.store(false, Ordering::Relaxed);
            poll.timer.remove();
        }
    }

    /// A snapshot arrived: it fills the rows when it belongs to the open panel and the open load.
    pub(crate) fn on_statistics(
        self: &Rc<Self>,
        token: &Arc<AtomicBool>,
        loaded_at: Option<Instant>,
        snapshot: Option<&PlaybackStatistics>,
    ) {
        let active = self
            .s
            .borrow()
            .statistics_poll
            .as_ref()
            .is_some_and(|poll| Arc::ptr_eq(&poll.token, token));
        if !active {
            return;
        }
        let open = self.controller.media().map(|m| m.loaded_at);
        let current = snapshot.filter(|_| snapshot_is_current(loaded_at, open));
        self.set_statistics_rows(current);
    }

    /// Shows `snapshot`, or dashes, in the open panel; the screen is redrawn only when a value changed.
    fn set_statistics_rows(&self, snapshot: Option<&PlaybackStatistics>) {
        let rows = statistics_rows(snapshot);
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics && s.rows != rows => {
                s.set_rows(rows);
                true
            }
            _ => false,
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    /// Another file loaded: the values of the old one go at once and the new ones are read now.
    pub(crate) fn statistics_file_changed(self: &Rc<Self>) {
        let token = self
            .s
            .borrow()
            .statistics_poll
            .as_ref()
            .map(|poll| Arc::clone(&poll.token));
        if let Some(token) = token {
            self.set_statistics_rows(None);
            self.controller.request_statistics(token);
        }
    }

    /// The copy button: the report on the clipboard, and a notice.
    pub(crate) fn copy_statistics(self: &Rc<Self>) {
        let text = self.layer.read(|m| match &m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Statistics => Some(report(&s.rows)),
            _ => None,
        });
        let Some(text) = text else { return };
        self.window.clipboard().set_text(&text);
        self.osd(
            || i18n::text(Key::StatisticsCopied).to_owned(),
            crate::theme::OSD_HOLD,
        );
    }
}

#[cfg(test)]
mod tests;
