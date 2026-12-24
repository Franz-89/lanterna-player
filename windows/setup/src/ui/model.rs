use std::io;

use lanterna_kit::strings::{Key, Lang, UI_LANGUAGES};

use crate::{InstallOptions, Progress, UninstallOptions};

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Install { data: &'static [u8], fixture: bool },
    Uninstall,
}

impl Mode {
    pub fn title(self) -> Key {
        match self {
            Self::Install { .. } => Key::SetupInstallTitle,
            Self::Uninstall => Key::SetupUninstallTitle,
        }
    }

    pub fn error_title(self) -> Key {
        match self {
            Self::Install { .. } => Key::SetupInstallFailed,
            Self::Uninstall => Key::SetupUninstallFailed,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Activity {
    pub done: u64,
    pub total: u64,
    pub status: Option<Progress>,
    pub cancelling: bool,
}

impl Activity {
    pub fn fraction(self) -> Option<f32> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
    }
}

#[derive(Debug)]
pub(super) enum Page {
    Welcome {
        version: String,
        /// Presence identifies an update even if the previous version is unknown.
        installed: Option<Option<String>>,
        desktop: bool,
        auto_update: bool,
    },
    Confirm {
        remove_data: bool,
    },
    Progress(Activity),
    Finish {
        version: String,
        launch: bool,
        default_player: bool,
    },
    Done,
    Error {
        error: io::Error,
        unchanged: bool,
        finish_actions: bool,
    },
}

impl Page {
    pub fn welcome(
        version: String,
        installed: Option<Option<String>>,
        desktop: bool,
        auto_update: Option<bool>,
    ) -> Self {
        let updating = installed.is_some();
        Self::Welcome {
            version,
            installed,
            desktop: updating && desktop,
            auto_update: !updating || auto_update.unwrap_or(true),
        }
    }

    pub fn error(error: io::Error, unchanged: bool) -> Self {
        Self::Error {
            error,
            unchanged,
            finish_actions: false,
        }
    }
}

pub(super) enum Operation {
    Install(InstallOptions),
    Uninstall(UninstallOptions),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Desktop,
    AutoUpdate,
    RemoveData,
    Launch,
    DefaultPlayer,
}

pub(super) struct Setup {
    pub mode: Mode,
    pub lang: Lang,
    pub page: Page,
    pub updating: bool,
}

impl Setup {
    pub fn new(mode: Mode, lang: Lang, page: Page) -> Self {
        let updating = matches!(
            &page,
            Page::Welcome {
                installed: Some(_),
                ..
            }
        );
        Self {
            mode,
            lang,
            page,
            updating,
        }
    }

    pub fn step_language(&mut self, step: i32) {
        if matches!(self.page, Page::Welcome { .. }) {
            let current = UI_LANGUAGES
                .iter()
                .position(|(code, _)| *code == self.lang.code())
                .unwrap_or(0);
            let next = (current as i32 + step).rem_euclid(UI_LANGUAGES.len() as i32) as usize;
            self.lang = Lang::from_code(UI_LANGUAGES[next].0).unwrap_or(self.lang);
        }
    }

    pub fn toggle(&mut self, choice: Choice) {
        let value = match (&mut self.page, choice) {
            (Page::Welcome { desktop, .. }, Choice::Desktop) => desktop,
            (Page::Welcome { auto_update, .. }, Choice::AutoUpdate) => auto_update,
            (Page::Confirm { remove_data }, Choice::RemoveData) => remove_data,
            (Page::Finish { launch, .. }, Choice::Launch) => launch,
            (Page::Finish { default_player, .. }, Choice::DefaultPlayer) => default_player,
            _ => return,
        };
        *value = !*value;
    }

    /// The installed version when the welcome page offers an older one over it. Starting the
    /// install then needs the user's confirmation first.
    pub fn downgrade_from(&self) -> Option<&str> {
        match &self.page {
            Page::Welcome {
                version,
                installed: Some(Some(installed)),
                ..
            } if crate::is_downgrade(version, installed) => Some(installed),
            _ => None,
        }
    }

    pub fn begin(&mut self) -> Option<Operation> {
        let operation = match &self.page {
            Page::Welcome {
                desktop,
                auto_update,
                ..
            } => Operation::Install(InstallOptions {
                desktop_shortcut: *desktop,
                auto_update: *auto_update,
                // The window asked for a confirmation before an older version got this far.
                allow_downgrade: true,
                ..InstallOptions::localized(self.lang.code(), self.lang)
            }),
            Page::Confirm { remove_data } => Operation::Uninstall(UninstallOptions {
                remove_user_data: *remove_data,
            }),
            _ => return None,
        };
        self.page = Page::Progress(Activity::default());
        Some(operation)
    }

    pub fn progress(&mut self, event: Progress) {
        if let Page::Progress(activity) = &mut self.page {
            if let Progress::Extract { done, total } = event {
                activity.done = done;
                activity.total = total;
            }
            activity.status = Some(event);
        }
    }

    pub fn completed(&mut self, result: io::Result<Option<String>>, unchanged: bool) {
        if matches!(self.page, Page::Progress(_)) {
            self.page = match result {
                Ok(Some(version)) => Page::Finish {
                    version,
                    launch: true,
                    default_player: true,
                },
                Ok(None) => Page::Done,
                Err(error) => Page::error(error, unchanged),
            };
        }
    }

    pub fn status(&self, activity: Activity) -> Key {
        if activity.cancelling {
            return Key::SetupCancelling;
        }
        match activity.status {
            Some(Progress::ClosingApp) => Key::SetupClosingApp,
            Some(Progress::Finishing) => Key::SetupFinishing,
            _ => match self.mode {
                Mode::Install { .. } if self.updating => Key::SetupUpdating,
                Mode::Install { .. } => Key::SetupInstalling,
                Mode::Uninstall => Key::SetupUninstalling,
            },
        }
    }
}

#[cfg(test)]
mod tests;
