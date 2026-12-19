//! The application side of updates: the periodic check and the install on exit.

use crate::app::App;
use crate::app::TIMER_UPDATE;
use crate::video::engine::CoreEvent;
use std::path::PathBuf;
use std::sync::Arc;
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

impl App {
    pub fn exit_update_info(&self) -> (PathBuf, bool, bool) {
        (
            self.data_dir.clone(),
            self.opts.updates_allowed && (self.auto_update_enabled() || self.manual_update_ready),
            self.opts.measure,
        )
    }

    fn registry_auto_update(&self) -> Option<bool> {
        *self
            .registry_auto_update
            .get_or_init(crate::updates::update::read_registry_auto_update)
    }

    pub(crate) fn auto_update_enabled(&self) -> bool {
        crate::updates::update::is_enabled(self.settings.auto_update, self.registry_auto_update())
    }

    pub fn on_update_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
        }
        self.trigger_update_tasks(true);
    }

    pub(crate) fn trigger_update_tasks(&mut self, check_feed: bool) {
        if self.opts.measure || self.shutting_down {
            return;
        }
        let need_version = !self.startup_version_checked;
        let need_feed = check_feed
            && !self.update_checked
            && self.opts.updates_allowed
            && self.auto_update_enabled();
        if check_feed {
            self.update_checked = true;
        }
        if need_version {
            self.startup_version_checked = true;
        }
        if !need_version && !need_feed {
            return;
        }
        let data_dir = self.data_dir.clone();
        let events = Arc::clone(&self.events);
        let spawned = std::thread::Builder::new()
            .name("lanterna-update".into())
            .spawn(move || {
                if need_version
                    && let Some(ver) = crate::updates::update::check_startup_version(&data_dir)
                {
                    events.push(CoreEvent::UpdateNotice(ver));
                }
                if need_feed {
                    crate::updates::update::check_and_download(&data_dir, false);
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot start update thread: {e}");
        }
    }
}
