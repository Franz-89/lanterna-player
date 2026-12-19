//! Device-independent layout shared by the renderer and the native accessibility controls.

use std::io;
use std::path::Path;

use lanterna_kit::controls::{
    draw_control_frame, draw_honey_face, draw_lantern_with_glow, draw_stepper, draw_switch,
};
use lanterna_kit::gfx::{Align, Canvas, Fonts, Result};
use lanterna_kit::strings::{Key, UI_LANGUAGES, text_in};
use lanterna_kit::theme::{self, Color};
use lanterna_kit::util::Rect;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;

use super::message;
use super::model::{Choice, Page, Setup};

pub(super) const WIDTH: f32 = 560.0;
pub(super) const HEIGHT: f32 = 440.0;
const INSET: f32 = 42.0;
const PAD: f32 = 22.0;
const BUTTON_HEIGHT: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Id {
    Heading,
    Detail,
    Folder,
    Version,
    Log,
    LanguageLabel,
    Language,
    Previous,
    Next,
    Choice(Choice),
    Progress,
    Primary,
    Cancel,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Text,
    Toggle(bool),
    Value,
    Arrow,
    Button,
    Progress(Option<f32>),
}

#[derive(Clone)]
pub(super) struct Item {
    pub id: Id,
    pub kind: Kind,
    pub rect: Rect,
    pub name: String,
}

impl Item {
    pub fn tab_stop(&self) -> bool {
        matches!(self.kind, Kind::Toggle(_) | Kind::Button | Kind::Value)
    }
}

struct Text {
    item: usize,
    format: IDWriteTextFormat,
    color: Color,
    rect: Rect,
    shortened: Option<String>,
}

struct Stepper {
    rect: Rect,
    value: &'static str,
}

#[derive(Default)]
pub(super) struct Interaction {
    pub hot: Option<Id>,
    pub pressed: Option<Id>,
    pub focused: Option<Id>,
}

impl Interaction {
    fn highlight(&self, id: Id) -> Option<Color> {
        if self.pressed == Some(id) {
            Some(theme::PRESSED_BG)
        } else if self.hot == Some(id) {
            Some(theme::HOVER_BG)
        } else {
            None
        }
    }
}

pub(super) struct Scene {
    size: (f32, f32),
    lantern_y: f32,
    lantern_scale: f32,
    glow: f32,
    glass: Option<Rect>,
    stepper: Option<Stepper>,
    pub items: Vec<Item>,
    texts: Vec<Text>,
}

impl Scene {
    pub fn set_fraction(&mut self, fraction: Option<f32>) {
        if let Some(progress) = self.items.iter_mut().find(|item| item.id == Id::Progress) {
            progress.kind = Kind::Progress(fraction);
        }
    }

    pub fn new(
        setup: &Setup,
        fonts: &Fonts,
        size: (f32, f32),
        dir: &Path,
        log: &Path,
    ) -> Result<Self> {
        let (w, h) = size;
        let button_top = h - BUTTON_HEIGHT - 19.0;
        let mut scene = Self {
            size,
            lantern_y: 70.0,
            lantern_scale: 1.0,
            glow: 1.0,
            glass: None,
            stepper: None,
            items: Vec::new(),
            texts: Vec::new(),
        };
        let body = fonts.wrapped(theme::FONT_BODY, Align::Left, setup.lang)?;
        let center = fonts.wrapped(15.0, Align::Center, setup.lang)?;
        let note = fonts.wrapped(theme::FONT_SMALL, Align::Left, setup.lang)?;
        let heading = fonts.wrapped(27.0, Align::Center, setup.lang)?;
        let tr = |key| text_in(setup.lang, key);
        let width = w - 2.0 * INSET;
        let centered = |y| Rect::new(INSET, y, width, 0.0);
        let inner = |y| Rect::new(INSET + PAD, y, width - 2.0 * PAD, 0.0);
        let primary = match &setup.page {
            Page::Welcome {
                version,
                installed,
                desktop,
                auto_update,
            } => {
                scene.lantern_y = 63.0;
                scene.text(
                    Id::Heading,
                    tr(Key::AppName),
                    Rect::new(0.0, 109.0, w, 46.0),
                    &fonts.empty_name,
                    theme::TEXT,
                );
                if let Some(old) = installed {
                    let versions = match old {
                        Some(old) if old != version => format!("{old} → {version}"),
                        _ => version.clone(),
                    };
                    scene.paragraph(
                        fonts,
                        Id::Version,
                        &versions,
                        centered(153.0),
                        &center,
                        theme::TEXT_DIM,
                    )?;
                }
                let top = 177.0;
                let language = Rect::new(
                    w - INSET - PAD - 222.0,
                    top + 11.0,
                    222.0,
                    theme::SETTINGS_CONTROL_H,
                );
                scene.language(
                    setup,
                    language,
                    Rect::new(INSET + PAD, language.y, 168.0, language.h),
                    &fonts.body,
                );
                let y = scene.toggle(
                    fonts,
                    Choice::Desktop,
                    tr(Key::SetupDesktop),
                    *desktop,
                    inner(top + 53.0),
                    &body,
                )?;
                let y = scene.toggle(
                    fonts,
                    Choice::AutoUpdate,
                    tr(Key::SetupAutoUpdate),
                    *auto_update,
                    inner(y),
                    &body,
                )?;
                let folder = message(setup.lang, Key::SetupFolder, &dir.to_string_lossy());
                let bottom = scene.paragraph(
                    fonts,
                    Id::Folder,
                    &folder,
                    Rect {
                        h: button_top - 20.0 - (y + 5.0),
                        ..inner(y + 5.0)
                    },
                    &note,
                    theme::TEXT_DIM,
                )?;
                scene.glass = Some(Rect::new(INSET, top, width, bottom + 12.0 - top));
                if installed.as_ref().is_some_and(|old| old.as_ref() == Some(version)) {
                    Key::SetupReinstall
                } else if installed.is_some() {
                    Key::SetupUpdate
                } else {
                    Key::SetupInstall
                }
            }
            Page::Confirm { remove_data } => {
                scene.glow = 0.42;
                let y = scene.paragraph(
                    fonts,
                    Id::Heading,
                    tr(Key::SetupUninstallConfirm),
                    centered(130.0),
                    &heading,
                    theme::TEXT,
                )?;
                let y = scene.paragraph(
                    fonts,
                    Id::Detail,
                    tr(Key::SetupUninstallDetails),
                    centered(y + 10.0),
                    &center,
                    theme::TEXT_DIM,
                )?;
                let top = y + 22.0;
                let bottom = scene.toggle(
                    fonts,
                    Choice::RemoveData,
                    tr(Key::SetupRemoveData),
                    *remove_data,
                    inner(top + 8.0),
                    &body,
                )?;
                scene.glass = Some(Rect::new(INSET, top, width, bottom + 8.0 - top));
                Key::SetupUninstall
            }
            Page::Progress(activity) => {
                scene.lantern_y = 157.0;
                scene.lantern_scale = 1.3;
                let fraction = activity.fraction();
                let y = scene.paragraph(
                    fonts,
                    Id::Heading,
                    tr(setup.status(*activity)),
                    centered(240.0),
                    &center,
                    theme::TEXT,
                )?;
                scene.item(
                    Id::Progress,
                    Kind::Progress(fraction),
                    Rect::new(INSET + PAD, y + 17.0, width - 2.0 * PAD, 5.0),
                    tr(setup.status(*activity)),
                );
                return Ok(scene);
            }
            Page::Finish {
                version,
                launch,
                default_player,
            } => {
                let title = if setup.updating {
                    message(setup.lang, Key::SetupUpdated, version)
                } else {
                    tr(Key::SetupInstalled).into()
                };
                let y = scene.paragraph(
                    fonts,
                    Id::Heading,
                    &title,
                    centered(131.0),
                    &heading,
                    theme::TEXT,
                )?;
                let top = y + 22.0;
                let y = scene.toggle(
                    fonts,
                    Choice::Launch,
                    tr(Key::SetupLaunch),
                    *launch,
                    inner(top + 10.0),
                    &body,
                )?;
                let bottom = scene.toggle(
                    fonts,
                    Choice::DefaultPlayer,
                    tr(Key::SetupDefaultPlayer),
                    *default_player,
                    inner(y),
                    &body,
                )?;
                scene.glass = Some(Rect::new(INSET, top, width, bottom + 10.0 - top));
                Key::SetupFinish
            }
            Page::Done => {
                scene.lantern_y = 123.0;
                scene.lantern_scale = 1.15;
                scene.paragraph(
                    fonts,
                    Id::Heading,
                    tr(Key::SetupUninstalled),
                    centered(195.0),
                    &heading,
                    theme::TEXT,
                )?;
                Key::PipClose
            }
            Page::Error {
                error,
                unchanged,
                finish_actions,
            } => {
                scene.lantern_y = 58.0;
                scene.lantern_scale = 0.83;
                scene.glow = 0.42;
                let title = if *finish_actions {
                    Key::SetupInstalled
                } else {
                    setup.mode.error_title()
                };
                let y = scene.paragraph(
                    fonts,
                    Id::Heading,
                    tr(title),
                    centered(106.0),
                    &heading,
                    theme::TEXT,
                )?;
                let top = y + 12.0;
                let summary: String = if *finish_actions {
                    tr(Key::SetupFinishActionsFailed).into()
                } else if error
                    .get_ref()
                    .is_some_and(|inner| inner.is::<crate::restart::ManagerError>())
                {
                    tr(Key::SetupErrorRestart).into()
                } else {
                    match error.kind() {
                        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                            tr(Key::SetupErrorAccess).into()
                        }
                        io::ErrorKind::ResourceBusy => tr(Key::SetupErrorBusy).into(),
                        io::ErrorKind::StorageFull => tr(Key::SetupErrorSpace).into(),
                        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => {
                            tr(Key::SetupErrorPayload).into()
                        }
                        io::ErrorKind::AlreadyExists => tr(Key::SetupErrorForeign).into(),
                        // The English detail of the engine is in the log, not on this page.
                        _ => tr(Key::SetupErrorGeneric).into(),
                    }
                };
                let mut y = scene.paragraph(
                    fonts,
                    Id::Detail,
                    &summary,
                    Rect {
                        h: 74.0,
                        ..inner(top + 14.0)
                    },
                    &body,
                    theme::TEXT,
                )?;
                if *unchanged {
                    // This is also the accessible label for the recovery status.
                    y = scene.paragraph(
                        fonts,
                        Id::Version,
                        tr(Key::SetupUnchanged),
                        inner(y + 8.0),
                        &body,
                        theme::TEXT,
                    )?;
                }
                if !log.as_os_str().is_empty() {
                    let message = message(setup.lang, Key::SetupLog, &log.to_string_lossy());
                    y = scene.paragraph(
                        fonts,
                        Id::Log,
                        &message,
                        Rect {
                            h: button_top - 22.0 - (y + 8.0),
                            ..inner(y + 8.0)
                        },
                        &note,
                        theme::TEXT_DIM,
                    )?;
                }
                scene.glass = Some(Rect::new(INSET, top, width, y + 14.0 - top));
                Key::PipClose
            }
        };
        let primary_label = tr(primary);
        let pw = (fonts.measure(primary_label, &fonts.button) + 52.0).max(154.0);
        let y = button_top;
        let mut x = (w - pw) / 2.0;
        if matches!(setup.page, Page::Confirm { .. }) {
            let cancel = tr(Key::SetupCancel);
            let cw = (fonts.measure(cancel, &fonts.button) + 42.0).max(108.0);
            x = (w - (pw + 12.0 + cw)) / 2.0;
            scene.item(
                Id::Primary,
                Kind::Button,
                Rect::new(x, y, pw, BUTTON_HEIGHT),
                primary_label,
            );
            scene.item(
                Id::Cancel,
                Kind::Button,
                Rect::new(x + pw + 12.0, y, cw, BUTTON_HEIGHT),
                cancel,
            );
        } else {
            scene.item(
                Id::Primary,
                Kind::Button,
                Rect::new(x, y, pw, BUTTON_HEIGHT),
                primary_label,
            );
        }
        Ok(scene)
    }

    fn item(&mut self, id: Id, kind: Kind, rect: Rect, name: &str) -> usize {
        let index = self.items.len();
        self.items.push(Item {
            id,
            kind,
            rect,
            name: name.into(),
        });
        index
    }

    fn text(&mut self, id: Id, name: &str, rect: Rect, format: &IDWriteTextFormat, color: Color) {
        let item = self.item(id, Kind::Text, rect, name);
        self.texts.push(Text {
            item,
            format: format.clone(),
            color,
            rect,
            shortened: None,
        });
    }

    fn paragraph(
        &mut self,
        fonts: &Fonts,
        id: Id,
        name: &str,
        mut rect: Rect,
        format: &IDWriteTextFormat,
        color: Color,
    ) -> Result<f32> {
        let available = rect.h;
        rect.h = fonts.wrapped_height(name, format, rect.w)?;
        if available > 0.0 && rect.h > available {
            // Preserve the full text for accessibility and keep both ends of a long path visible.
            let chars: Vec<_> = name.chars().collect();
            let mut shortened = String::from("…");
            let (mut low, mut high) = (0, chars.len());
            while low + 1 < high {
                let keep = (low + high) / 2;
                let head = keep.div_ceil(2);
                let tail = chars.len() - keep / 2;
                let candidate: String = chars[..head]
                    .iter()
                    .copied()
                    .chain(['…'])
                    .chain(chars[tail..].iter().copied())
                    .collect();
                if fonts.wrapped_height(&candidate, format, rect.w)? <= available {
                    shortened = candidate;
                    low = keep;
                } else {
                    high = keep;
                }
            }
            rect.h = fonts.wrapped_height(&shortened, format, rect.w)?;
            let item = self.item(id, Kind::Text, rect, name);
            self.texts.push(Text {
                item,
                format: format.clone(),
                color,
                rect,
                shortened: Some(shortened),
            });
            return Ok(rect.bottom());
        }
        self.text(id, name, rect, format, color);
        Ok(rect.bottom())
    }

    fn toggle(
        &mut self,
        fonts: &Fonts,
        choice: Choice,
        name: &str,
        on: bool,
        mut rect: Rect,
        body: &IDWriteTextFormat,
    ) -> Result<f32> {
        let text_height = fonts.wrapped_height(name, body, rect.w - 66.0)?;
        rect.h = (text_height + 12.0).max(42.0);
        let item = self.item(Id::Choice(choice), Kind::Toggle(on), rect, name);
        self.texts.push(Text {
            item,
            format: body.clone(),
            color: theme::TEXT,
            rect: Rect::new(
                rect.x,
                rect.y + (rect.h - text_height) / 2.0,
                rect.w - 66.0,
                text_height,
            ),
            shortened: None,
        });
        Ok(rect.bottom())
    }

    fn language(&mut self, setup: &Setup, rect: Rect, label: Rect, body: &IDWriteTextFormat) {
        let value = UI_LANGUAGES
            .iter()
            .find(|(lang, _)| *lang == setup.lang)
            .map_or("", |(_, label)| *label);
        let arrow = theme::SETTINGS_CONTROL_H;
        self.text(
            Id::LanguageLabel,
            text_in(setup.lang, Key::SettingUiLanguage),
            label,
            body,
            theme::TEXT,
        );
        self.item(Id::Language, Kind::Value, rect.inflate(-arrow, 0.0), value);
        self.item(
            Id::Previous,
            Kind::Arrow,
            Rect::new(rect.x, rect.y, arrow, rect.h),
            text_in(setup.lang, Key::SetupPrevLanguage),
        );
        self.item(
            Id::Next,
            Kind::Arrow,
            Rect::new(rect.right() - arrow, rect.y, arrow, rect.h),
            text_in(setup.lang, Key::SetupNextLanguage),
        );
        self.stepper = Some(Stepper { rect, value });
    }

    pub fn draw(&self, c: &Canvas, action: &Interaction, pulse: Option<f32>) -> Result<()> {
        c.fill_rrect(
            Rect::new(0.0, 0.0, self.size.0 + 1.0, self.size.1 + 1.0),
            0.0,
            Color::rgba(0.032, 0.036, 0.049, 1.0),
        );
        draw_lantern_with_glow(
            c,
            self.size.0 * 0.5,
            self.lantern_y,
            self.lantern_scale,
            self.glow * pulse.map_or(1.0, |phase| 0.70 + 0.55 * phase),
        )?;
        if let Some(glass) = self.glass {
            c.glass(glass, theme::SETTINGS_RADIUS, theme::SETTINGS_BG)?;
        }
        if let Some(stepper) = &self.stepper {
            let focused = matches!(action.focused, Some(Id::Language | Id::Previous | Id::Next));
            draw_control_frame(c, stepper.rect, focused);
            draw_stepper(
                c,
                stepper.rect,
                stepper.value,
                [action.highlight(Id::Previous), action.highlight(Id::Next)],
            );
        }
        for item in &self.items {
            let r = item.rect;
            let focused = action.focused == Some(item.id);
            match item.kind {
                Kind::Toggle(on) => {
                    if let Some(bg) = action.highlight(item.id) {
                        c.fill_rrect(r.inflate(8.0, -2.0), theme::CONTROL_RADIUS, bg.faded(0.55));
                    }
                    let pill = Rect::new(
                        r.right() - theme::SWITCH_W,
                        r.center().1 - theme::SWITCH_H / 2.0,
                        theme::SWITCH_W,
                        theme::SWITCH_H,
                    );
                    draw_switch(c, pill, on, focused)?;
                }
                Kind::Button => {
                    let primary = item.id == Id::Primary;
                    if primary {
                        draw_honey_face(
                            c,
                            r,
                            action.hot == Some(item.id),
                            action.pressed == Some(item.id),
                        )?;
                    } else {
                        c.fill_rrect(
                            r,
                            r.h / 2.0,
                            action.highlight(item.id).unwrap_or(theme::BUTTON_BG),
                        );
                        c.rim(r, r.h / 2.0)?;
                    }
                    c.text(
                        &item.name,
                        r,
                        &c.fonts.button,
                        if primary { theme::INK } else { theme::TEXT },
                    );
                    if focused {
                        c.focus(r, r.h / 2.0);
                    }
                }
                Kind::Progress(fraction) => {
                    c.fill_rrect(r, r.h / 2.0, theme::SLIDER_REST);
                    if let Some(fraction) = fraction.filter(|&fraction| fraction > 0.0) {
                        c.fill_rrect(
                            Rect {
                                w: r.w * fraction,
                                ..r
                            },
                            r.h / 2.0,
                            theme::WARM,
                        );
                    } else if fraction.is_none() {
                        let segment = r.w * 0.25;
                        let x = r.x + (r.w - segment) * pulse.unwrap_or(0.5);
                        c.fill_rrect(Rect::new(x, r.y, segment, r.h), r.h / 2.0, theme::WARM);
                    }
                }
                _ => {}
            }
        }
        for text in &self.texts {
            let item = &self.items[text.item];
            c.text(
                text.shortened.as_deref().unwrap_or(&item.name),
                text.rect,
                &text.format,
                text.color,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{Activity, Mode};
    use super::*;
    use lanterna_kit::strings::Lang;

    #[test]
    fn long_paths_keep_the_full_accessible_label_without_covering_the_button() {
        let fonts = Fonts::new().unwrap();
        let setup = Setup::new(
            Mode::Install {
                data: &[],
                fixture: false,
            },
            Lang::De,
            Page::welcome("0.3.0".into(), None, false, None),
        );
        let dir = format!(r"C:\{}\Lanterna", "long-folder\\".repeat(50));
        let scene = Scene::new(
            &setup,
            &fonts,
            (WIDTH, HEIGHT),
            Path::new(&dir),
            Path::new(""),
        )
        .unwrap();
        let folder = scene
            .texts
            .iter()
            .find(|text| scene.items[text.item].id == Id::Folder)
            .unwrap();
        assert!(scene.items[folder.item].name.ends_with(&dir));
        let label = folder.shortened.as_deref().unwrap();
        assert!(label.contains('…') && label.ends_with("Lanterna"));
        let button = scene
            .items
            .iter()
            .find(|item| item.id == Id::Primary)
            .unwrap();
        assert!(scene.glass.unwrap().bottom() + 8.0 <= button.rect.y);
    }

    #[test]
    fn translated_pages_fit_at_the_designed_window_size() {
        let fonts = Fonts::new().unwrap();
        let dir = Path::new(r"C:\Users\Lanterna Setup Test\AppData\Local\Programs\Lanterna");
        let log = Path::new(r"C:\Users\Lanterna Setup Test\AppData\Local\Temp\Lanterna-Setup.log");
        for &lang in Lang::ALL {
            for page in [
                Page::welcome(
                    "0.3.0".into(),
                    Some(Some("0.2.0".into())),
                    true,
                    Some(false),
                ),
                Page::Confirm { remove_data: false },
                Page::Progress(Activity::default()),
                Page::Finish {
                    version: "0.3.0".into(),
                    launch: true,
                    default_player: true,
                },
                Page::Done,
                Page::error(
                    io::Error::other(
                        "Could not replace the installed files because a file was in use.",
                    ),
                    true,
                ),
            ] {
                let mut setup = Setup::new(Mode::Uninstall, lang, page);
                setup.updating = true;
                let scene = Scene::new(&setup, &fonts, (WIDTH, HEIGHT), dir, log).unwrap();
                let button_top = scene
                    .items
                    .iter()
                    .find(|item| item.id == Id::Primary)
                    .map_or(HEIGHT, |item| item.rect.y);
                assert!(
                    scene
                        .glass
                        .is_none_or(|glass| glass.bottom() <= button_top - 8.0),
                    "{lang:?}: {:?}; glass {:?}, button at {button_top}",
                    setup.page,
                    scene.glass
                );
                for item in scene.items {
                    assert!(
                        item.rect.right() <= WIDTH && item.rect.bottom() <= HEIGHT,
                        "{lang:?}: {}",
                        item.name
                    );
                    if matches!(item.kind, Kind::Value) {
                        assert!(
                            fonts.measure(&item.name, &fonts.body) < item.rect.w,
                            "{lang:?}: {}",
                            item.name
                        );
                    }
                }
            }
        }
    }
}
