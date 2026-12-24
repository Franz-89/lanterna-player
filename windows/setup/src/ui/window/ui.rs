//! The setup window state: pages, focus, painting and the install flow.

use super::super::model::{Mode, Page, Setup};
use super::super::view::{Id, Interaction, Kind, Scene};
use super::TIMER;
use super::accessibility;
use super::child::Child;
use super::job::Event;
use super::job::Job;
use super::wndproc::client_dips;
use crate::Engine;
use lanterna_kit::anim;
use lanterna_kit::gfx::{Fonts, Gfx, Panel};
use lanterna_kit::strings::{Key, text_in};
use lanterna_kit::util::wide;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HINSTANCE, HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, PCWSTR};

pub(crate) struct Ui {
    pub(crate) hwnd: HWND,
    pub(crate) instance: HINSTANCE,
    pub(crate) setup: Setup,
    pub(crate) engine: Option<Engine>,
    pub(crate) sandbox: bool,
    pub(crate) dir: PathBuf,
    pub(crate) log: PathBuf,
    pub(crate) job: Option<Job>,
    pub(crate) gfx: Gfx,
    pub(crate) panel: Panel,
    pub(crate) scene: Scene,
    pub(crate) children: Vec<Child>,
    pub(crate) keyboard_focus: bool,
    /// The child that had the focus when the window was deactivated.
    pub(crate) last_focus: Option<HWND>,
    /// Changes for UI Automation clients, raised when the state is no longer borrowed.
    pub(crate) pending: Vec<accessibility::Change>,
    pub(crate) started: Option<Instant>,
    pub(crate) animate: bool,
    pub(crate) closed: bool,
    pub(crate) fatal: Option<Error>,
}

impl Ui {
    pub(crate) fn build_scene(&mut self, reset_focus: bool) -> windows::core::Result<()> {
        let title = wide(text_in(self.setup.lang, self.setup.mode.title()));
        unsafe { SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr()))? };
        let (size, scale) = client_dips(self.hwnd);
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Ok(());
        }
        self.scene = Scene::new(&self.setup, &self.gfx.fonts, size, &self.dir, &self.log)?;
        if reset_focus {
            for child in self.children.drain(..) {
                let _ = unsafe { DestroyWindow(child.hwnd) };
            }
        }
        self.sync_children(scale)?;
        if reset_focus {
            self.focus_page();
            self.announce_page();
        }
        self.paint()
    }

    /// Tells screen readers what the new page is, since no control got a name change for it.
    fn announce_page(&mut self) {
        let named = |id| {
            self.children
                .iter()
                .find(|child| child.item.id == id)
                .map(|child| (child.hwnd, child.item.name.clone()))
        };
        if let Some((hwnd, heading)) = named(Id::Heading) {
            let text = match named(Id::Detail) {
                Some((_, detail)) => format!("{heading}. {detail}"),
                None => heading,
            };
            self.pending
                .push(accessibility::Change::Announce { hwnd, text });
        }
    }

    pub(crate) fn focus_page(&self) {
        let target = if matches!(self.setup.page, Page::Welcome { .. }) {
            Id::Language
        } else {
            Id::Primary
        };
        let target = self
            .children
            .iter()
            .find(|child| child.item.id == target)
            .map_or(self.hwnd, |child| child.hwnd);
        let _ = unsafe { SetFocus(Some(target)) };
    }

    pub(crate) fn sync_children(&mut self, scale: f32) -> windows::core::Result<()> {
        let pending = &mut self.pending;
        self.children.retain(|child| {
            let keep = self.scene.items.iter().any(|item| item.id == child.item.id);
            if !keep {
                let _ = unsafe { DestroyWindow(child.hwnd) };
            }
            keep
        });
        for item in &self.scene.items {
            if let Some(child) = self
                .children
                .iter_mut()
                .find(|child| child.item.id == item.id)
            {
                child.sync(item, scale, pending)?;
            } else {
                self.children
                    .push(Child::create(self.hwnd, self.instance, item, scale)?);
            }
        }
        Ok(())
    }

    pub(crate) fn paint(&mut self) -> windows::core::Result<()> {
        let (size, scale) = client_dips(self.hwnd);
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Ok(());
        }
        let focus = unsafe { GetFocus() };
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            point = POINT {
                x: -32000,
                y: -32000,
            };
        }
        let hover = unsafe { WindowFromPoint(point) };
        let mut action = Interaction::default();
        for child in &self.children {
            if child.hwnd == focus && self.keyboard_focus {
                action.focused = Some(child.item.id);
            }
            if matches!(
                child.item.kind,
                Kind::Arrow | Kind::Toggle(_) | Kind::Button
            ) {
                if child.hwnd == hover {
                    action.hot = Some(child.item.id);
                }
                let state = unsafe { SendMessageW(child.hwnd, BM_GETSTATE, None, None) }.0 as u32;
                if state & BST_PUSHED != 0 {
                    action.pressed = Some(child.item.id);
                }
            }
        }
        let pulse = self
            .started
            .filter(|_| self.animate)
            .map(|started| anim::pulse(started.elapsed(), Duration::from_secs(3)));
        self.panel.paint(&self.gfx, size, scale, true, |canvas| {
            self.scene.draw(canvas, &action, pulse)
        })?;
        self.gfx.commit()
    }

    pub(crate) fn set_animation(&mut self) {
        let mut show = BOOL(0);
        // SPI_GETCLIENTAREAANIMATION reads the "Animation effects" accessibility setting.
        self.animate = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut show).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && show.as_bool();
        unsafe {
            if self.animate && self.started.is_some() {
                SetTimer(Some(self.hwnd), TIMER, 33, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
        }
    }

    pub(crate) fn activate(&mut self, id: Id) -> windows::core::Result<()> {
        match id {
            Id::Choice(choice) => self.setup.toggle(choice),
            Id::Previous | Id::Next => {
                self.setup
                    .step_language(if id == Id::Previous { -1 } else { 1 });
                self.gfx.fonts = Fonts::for_language(self.setup.lang)?;
            }
            Id::Cancel => return self.close(),
            Id::Primary => return self.primary(),
            _ => return Ok(()),
        }
        self.build_scene(false)
    }

    fn primary(&mut self) -> windows::core::Result<()> {
        match &self.setup.page {
            Page::Finish {
                launch,
                default_player,
                ..
            } => {
                if let Err(error) =
                    super::super::shell::finish(&self.dir, *launch, *default_player, self.sandbox)
                {
                    self.setup.page = Page::Error {
                        error,
                        unchanged: false,
                        finish_actions: true,
                    };
                } else {
                    return self.close();
                }
            }
            Page::Error { .. } | Page::Done => return self.close(),
            Page::Welcome { .. }
                if matches!(self.setup.mode, Mode::Install { fixture: true, .. }) =>
            {
                let error = io::Error::other(text_in(self.setup.lang, Key::SetupFixture));
                log::error!("{error}");
                self.setup.page = Page::error(error, true);
            }
            _ => {
                if let Some(installed) = self.setup.downgrade_from()
                    && !self.confirm_downgrade(installed)
                {
                    // The box runs inside the borrow of the window state, so paint, size and DPI
                    // messages that arrived while it was open were skipped: lay the page out again.
                    return self.build_scene(false);
                }
                let Some(operation) = self.setup.begin() else {
                    return Ok(());
                };
                let Some(engine) = self.engine.take() else {
                    return Err(Error::from(windows::Win32::Foundation::E_UNEXPECTED));
                };
                match Job::start(self.hwnd, engine, self.setup.mode, operation) {
                    Ok(job) => {
                        self.job = Some(job);
                        self.started = Some(Instant::now());
                        self.set_animation();
                    }
                    Err(error) => self.setup.completed(Err(error), true),
                }
            }
        }
        self.build_scene(true)
    }

    /// Asks before an older version replaces a newer install. No is the default answer.
    fn confirm_downgrade(&self, installed: &str) -> bool {
        let lang = self.setup.lang;
        let text = wide(&crate::ui::message(
            lang,
            Key::SetupDowngradeConfirm,
            installed,
        ));
        let title = wide(text_in(lang, self.setup.mode.title()));
        // SAFETY: both buffers are NUL-terminated and outlive the modal call.
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            )
        };
        answer == IDYES
    }

    pub(crate) fn close(&mut self) -> windows::core::Result<()> {
        if let Page::Progress(activity) = &mut self.setup.page {
            if self.job.as_ref().is_some_and(Job::request_cancel) {
                activity.cancelling = true;
                self.build_scene(false)?;
            }
            return Ok(());
        }
        self.destroy()
    }

    pub(crate) fn destroy(&mut self) -> windows::core::Result<()> {
        self.closed = true;
        unsafe { DestroyWindow(self.hwnd) }
    }

    pub(crate) fn work_event(&mut self) -> windows::core::Result<()> {
        let Some(job) = &self.job else { return Ok(()) };
        let previous = match self.setup.page {
            Page::Progress(activity) => Some(self.setup.status(activity)),
            _ => None,
        };
        let mut complete = None;
        loop {
            match job.receiver.try_recv() {
                Ok(Event::Progress(event)) => self.setup.progress(event),
                Ok(Event::Complete {
                    result,
                    unchanged,
                    cancelled,
                }) => {
                    complete = Some((result, unchanged, cancelled));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let error = io::Error::other("The setup worker stopped unexpectedly");
                    complete = Some((Err(error), false, false));
                    break;
                }
            }
        }
        if let Some((result, unchanged, cancelled)) = complete {
            if let Some(job) = self.job.take() {
                let _ = job.worker.join();
            }
            // Only an explicit cancellation closes silently; any other result is shown.
            if cancelled || self.fatal.is_some() {
                return self.destroy();
            }
            self.started = None;
            self.set_animation();
            self.setup.completed(result, unchanged);
            return self.build_scene(true);
        }
        if let Page::Progress(activity) = self.setup.page {
            if previous != Some(self.setup.status(activity)) {
                return self.build_scene(false);
            }
            self.scene.set_fraction(activity.fraction());
            if let Some(item) = self.scene.items.iter().find(|item| item.id == Id::Progress)
                && let Some(child) = self
                    .children
                    .iter_mut()
                    .find(|child| child.item.id == Id::Progress)
            {
                child.sync(item, client_dips(self.hwnd).1, &mut self.pending)?;
            }
            return self.paint();
        }
        Ok(())
    }

    pub(crate) fn keyboard(&mut self, msg: &MSG) -> windows::core::Result<bool> {
        if msg.message != WM_KEYDOWN {
            return Ok(false);
        }
        let key = msg.wParam.0 as u16;
        let repeated = msg.lParam.0 & (1 << 30) != 0;
        self.keyboard_focus = true;
        match key {
            key if key == VK_TAB.0 => {
                let focus = unsafe { GetFocus() };
                let stops: Vec<_> = self
                    .children
                    .iter()
                    .filter(|child| child.item.tab_stop())
                    .collect();
                let backwards = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                if !stops.is_empty() {
                    let next = stops.iter().position(|child| child.hwnd == focus).map_or(
                        if backwards { stops.len() - 1 } else { 0 },
                        |at| {
                            if backwards {
                                (at + stops.len() - 1) % stops.len()
                            } else {
                                (at + 1) % stops.len()
                            }
                        },
                    );
                    let _ = unsafe { SetFocus(Some(stops[next].hwnd)) };
                    self.paint()?;
                }
            }
            key if key == VK_RETURN.0 => {
                if !repeated {
                    // Enter presses the focused button, and the primary action from anywhere else.
                    let focus = unsafe { GetFocus() };
                    let pressed = self
                        .children
                        .iter()
                        .find(|child| {
                            child.hwnd == focus && matches!(child.item.kind, Kind::Button)
                        })
                        .map(|child| child.item.id);
                    match pressed {
                        Some(id) => self.activate(id)?,
                        None => self.primary()?,
                    }
                }
            }
            key if key == VK_ESCAPE.0 => {
                if !repeated {
                    self.close()?;
                }
            }
            key if key == VK_LEFT.0 || key == VK_RIGHT.0 => {
                let focus = unsafe { GetFocus() };
                if self.children.iter().any(|child| {
                    child.hwnd == focus
                        && matches!(child.item.id, Id::Language | Id::Previous | Id::Next)
                }) {
                    self.activate(if key == VK_LEFT.0 {
                        Id::Previous
                    } else {
                        Id::Next
                    })?;
                } else {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
