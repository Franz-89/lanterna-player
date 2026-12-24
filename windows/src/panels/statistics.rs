//! Technical statistics in the shared glass overlay. Property reads run on the engine worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use lanterna_core::engine::player::PlaybackStatistics;
use lanterna_core::panels::statistics::{statistics_report, statistics_rows};

use crate::app::{App, TIMER_STATISTICS};
use crate::controls::osd::Osd;
use crate::input::text_of;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::PanelKind;
use crate::platform::clipboard;
use crate::strings::Key;
use crate::video::engine::CoreEvent;

impl App {
    pub(crate) fn toggle_statistics(&mut self) {
        if self.statistics_poll.is_some() {
            self.close_settings();
        } else if self.has_media && !self.win.is_pip() && self.ui.is_some() {
            if self.leave_editor_for(App::toggle_statistics) {
                return;
            }
            self.show_overlay(OverlayKind::Statistics, |app| {
                app.statistics_poll = Some(Arc::new(AtomicBool::new(true)));
                app.install_rows_panel(PanelKind::Statistics, statistics_rows(None, &text_of));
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
            let rows = statistics_rows(current, &text_of);
            if let Some(model) = self.settings_model()
                && model.rows() != rows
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
        let report = statistics_report(panel.rows(), &text_of, "\r\n");
        match clipboard::write(self.hwnd, &report) {
            Ok(()) => self.osd(Key::StatisticsCopied),
            Err(e) => {
                log::warn!("cannot copy statistics: {e}");
                self.osd(Osd::error(Key::StatisticsCopyFailed));
            }
        }
    }
}
