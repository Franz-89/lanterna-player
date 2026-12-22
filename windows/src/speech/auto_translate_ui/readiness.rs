//! Automatic translation: hardware probe, model readiness and the plan.

use crate::app::App;
use crate::speech::auto::{self, CacheLookup, FileState, Need};
use crate::speech::gpu::Hardware;
use crate::speech::{SpeechEvent, TranslateEvent, gpu, logic, models};
use crate::video::engine::CoreEvent;
use lanterna_core::speech::TranslationModel;
use lanterna_core::speech::catalog::CpuCheck;
use lanterna_core::speech::hardware::read_until_definitive;
use lanterna_core::speech::translate_worker::parts_missing;
use lanterna_core::{Track, TrackKind};
use std::sync::Arc;

impl App {
    pub(crate) fn auto_loaded(&mut self) {
        self.auto.file_load_begins();
        self.auto_show_subtitles();
        self.auto.took_over = Arc::default();
        self.auto.file = FileState {
            declined: self
                .info
                .as_ref()
                .is_some_and(|i| self.auto.declined.contains(&i.path)),
            ..FileState::default()
        };
        self.auto.lookup = CacheLookup::default();
        self.auto_recheck_source();
        self.auto_refresh_engine();
    }

    pub(crate) fn auto_recheck_source(&mut self) {
        self.auto.request += 1;
        self.auto.lookup.recheck();
        self.auto.resume = None;
    }

    pub(crate) fn auto_refresh_engine(&mut self) {
        self.auto.readiness.invalidate();
    }

    pub(crate) fn auto_downloaded(&mut self) {
        self.auto_refresh_engine();
        self.auto_probe();
    }

    /// Starts a single background hardware probe (applying debug overrides in debug builds).
    pub(crate) fn hardware_probe(&mut self) {
        if self.auto.hardware.is_some() || self.auto.detecting {
            return;
        }
        self.auto.detecting = true;
        let events = Arc::clone(&self.events);
        std::thread::spawn(move || {
            // A retryable Vulkan enumeration is tried again here, off the window thread, before the
            // window is told that the card is not known.
            let pause = std::time::Duration::from_millis(1500);
            let reading = read_until_definitive(6, pause, gpu::read);
            events.push(CoreEvent::Speech(SpeechEvent::Translate(
                TranslateEvent::Hardware {
                    hardware: reading.hardware,
                    definitive: reading.definitive,
                },
            )));
        });
    }

    /// The processor check in force: with the calibration-time debug override active the saved one is
    /// not consulted and the one of this session (never saved) is.
    pub(crate) fn translation_cpu_check(&self) -> Option<&CpuCheck> {
        models::effective_cpu_check(
            &models::DebugOverrides::from_env(),
            self.settings.translation_cpu_check.as_ref(),
            self.auto.session_check.as_ref(),
        )
    }

    pub(crate) fn translation_capacity(&self) -> Option<models::Capacity> {
        let hw = self.auto.hardware.as_ref()?;
        Some(models::capacity(
            hw,
            gpu::available_ram(),
            self.translation_cpu_check(),
        ))
    }

    fn translation_plan(&self) -> Option<models::Plan> {
        let cap = self.translation_capacity()?;
        models::choose(self.settings.translation_choice, &cap)
    }

    /// The plan in force now; a change of it (to another model or to none) drops the cached readiness.
    fn auto_plan(&mut self) -> Option<models::Plan> {
        let plan = self.translation_plan();
        self.auto.readiness.sync(plan.map(|p| p.model));
        plan
    }

    pub(crate) fn auto_probe(&mut self) {
        self.hardware_probe();
        let Some(plan) = self.auto_plan() else {
            return;
        };
        let Some(request) = self.auto.readiness.begin(plan.model) else {
            return;
        };
        let (events, models_dir, model) = (
            Arc::clone(&self.events),
            self.speech.dirs.models.clone(),
            plan.model,
        );
        std::thread::spawn(move || {
            let missing = parts_missing(&models_dir, model);
            events.push(CoreEvent::Speech(SpeechEvent::Translate(
                TranslateEvent::Readiness {
                    request,
                    model: Some(model),
                    missing,
                },
            )));
        });
    }

    pub(crate) fn auto_hardware(&mut self, hw: Arc<Hardware>, definitive: bool) {
        self.auto.hardware = Some(hw);
        self.auto.hardware_definitive = definitive;
        self.auto.detecting = false;
    }

    pub(crate) fn auto_readiness(&mut self, request: u64, model: TranslationModel, missing: bool) {
        // The reply is accepted only for the plan in force now.
        self.auto_plan();
        if self.auto.readiness.accept(request, model, missing) {
            self.auto_check();
        }
    }

    pub(crate) fn auto_ready(&self) -> bool {
        let Some(cap) = self.translation_capacity() else {
            return false;
        };
        let plan = models::choose(self.settings.translation_choice, &cap);
        let missing = plan
            .and_then(|p| self.auto.readiness.missing_for(p.model))
            .unwrap_or(true);
        auto::engine_ready(plan, missing, cap.cpu)
    }

    fn subtitle_language(&self, track: &Track) -> Option<String> {
        if Some(track.id) == self.speech_track_id() {
            self.speech_language()
        } else if Some(track.id) == self.translated_id() {
            self.translate.target.clone()
        } else {
            track.lang.clone()
        }
    }

    pub(crate) fn auto_need(&self, target: &str, available: bool) -> Need {
        let selected = self.selected_subtitle();
        Need {
            selected_lang: selected.and_then(|t| self.subtitle_language(t)),
            selected_is_text: selected.is_some_and(|t| !logic::is_image_codec(t.codec.as_deref())),
            other_langs: self
                .info
                .iter()
                .flat_map(|i| &i.tracks)
                .filter(|t| t.kind == TrackKind::Subtitle && Some(t.id) != self.st.subtitle_track)
                .map(|t| self.subtitle_language(t))
                .collect(),
            target: target.to_string(),
            available,
        }
    }

    pub(crate) fn auto_available(&self) -> bool {
        auto::available(
            self.has_media,
            self.cast_active(),
            self.info.as_ref().map(|i| i.path.as_str()),
            self.st.path.as_deref(),
        )
    }
}
