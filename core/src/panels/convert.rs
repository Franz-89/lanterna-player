//! The panel that converts files. It draws a [`View`] of the conversion session and reports what
//! the user asks as an [`Outcome`]; it changes nothing by itself, so the app applies the outcome
//! to the session and hands the new view to [`ConvertPanel::update`].
//!
//! What can be used is in [`ConvertPanel::parts`], what is only shown in
//! [`ConvertPanel::blocks`]; the [title](ConvertPanel::title) stands in the header beside the
//! close button. Names are whole: the app cuts a line that does not fit.

use std::collections::HashMap;
use std::mem::discriminant;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::settings::{NoteHeights, NoteSetting, PanelTexts};
use super::text::{failure_id, fill, loss_id};
use super::{BOTTOM_GAP, PanelKey, Scroll, WHEEL_STEP};
use super::{clamp_scroll, close_rect, in_viewport, scroll_key_offset, viewport_height};
use crate::controls::Rect;
use crate::convert::{
    Destination, Failure, Format, Group, Kind, Loss, Notice, Phase, Progress, Quality, Summary,
    View, Warning,
};
use crate::theme::{SETTINGS_CONTROL_H, SETTINGS_HEADER_H, SETTINGS_PAD};

/// Room left above and below a part, inside what scrolls, for the ring of its focus.
const FOCUS_ROOM: f32 = 6.0;

#[cfg(test)]
mod tests;

/// The least time between two redraws asked for by the session's threads.
const FRAME: Duration = Duration::from_millis(16);

/// Height of a format button and the space between two.
const FORMAT_H: f32 = 32.0;
const GAP: f32 = 6.0;
/// The narrowest a format button is, when the panel has room for more than one.
const FORMAT_MIN_W: f32 = 92.0;
/// Texts are measured in the small font of the notes: how much wider the same words are on a
/// button, and the room kept at each side of them.
const BUTTON_SCALE: f32 = 1.25;
const BUTTON_INSET: f32 = 8.0;
/// A width no text of a button reaches.
const UNWRAPPED_W: f32 = 4096.0;
const HEADING_H: f32 = 28.0;
const LINE_H: f32 = 21.0;
/// Least height of a note.
const NOTE_MIN_H: f32 = 18.0;
const BAR_H: f32 = 8.0;
/// Space between the sections.
const SECTION_GAP: f32 = 14.0;
/// The most failed files listed.
const FAILURES_SHOWN: usize = 100;
const QUALITIES: [(Quality, &str); 3] = [
    (Quality::High, "convert_high"),
    (Quality::Medium, "convert_medium"),
    (Quality::Small, "convert_small"),
];

/// A part of the panel that takes the pointer or the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Close,
    AddFiles,
    AddFolder,
    /// Format `.1` of the group of this kind.
    Format(Kind, usize),
    /// Quality `.1` of the group of this kind, from high to small.
    Quality(Kind, usize),
    Beside,
    ChooseFolder,
    Convert,
    Cancel,
    ShowFolder,
    Again,
    /// A file that was not converted: it only takes the focus, so that the list can be read.
    Failure(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
    AddFiles,
    AddFolder,
    Choose(Kind, Format),
    Quality(Kind, Quality),
    Beside,
    ChooseFolder,
    Convert,
    Cancel,
    /// One of the new files: the app shows its folder with the file selected.
    ShowFolder(PathBuf),
    Again,
}

/// A part as it is drawn and as a screen reader is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct PartView {
    pub part: Part,
    pub rect: Rect,
    /// What is written on it; the file name of a failure.
    pub text: String,
    /// Why a failed file was not converted, written under its name; else empty.
    pub detail: String,
    /// The name for screen readers, which says the group of a choice.
    pub name: String,
    /// For one choice of several, whether it is the chosen one; `None` for a button.
    pub selected: Option<bool>,
    pub enabled: bool,
    /// The button the panel is waiting for.
    pub primary: bool,
    /// A quality that stands beside the others of its row: they are one control, with one of
    /// [`ConvertPanel::frames`] around them.
    pub joined: bool,
}

/// What a block says, whatever else is shown around it: the apps tell the texts apart by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockId {
    /// The list is empty.
    Empty,
    /// The heading of a group.
    Group(Kind),
    /// Why a group offers no format.
    GroupNote(Kind),
    /// How many videos need no encoding.
    Copied,
    /// The line above the audio formats of a video.
    SoundOnly(Kind),
    Quality(Kind),
    SaveIn,
    Folder,
    CannotWrite,
    Warning(Loss),
    /// What the new files are without, at the end of a batch.
    Lost(Loss),
    /// Why Convert is greyed.
    Preparing,
    Count,
    Progress,
    Current,
    DiskFull,
    Made,
    Skipped,
    NotSmaller,
    WithoutCard,
    Left,
    FailedHeading,
    More,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockKind {
    /// The title of a section.
    Heading,
    /// A line of plain text, or a name the app cuts when it does not fit.
    Line,
    /// The chosen folder: the app cuts it with [`cut_path`].
    Path,
    /// Text in the small font, wrapped.
    Note,
    /// A note the user should not miss.
    Warning,
    /// The bar of the whole batch, filled this far from 0 to 1; its text is its spoken name.
    Progress(f32),
}

/// Something that is only shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub rect: Rect,
    pub text: String,
}

/// What is shown, a part or a block, by its place in [`ConvertPanel::parts`] or
/// [`ConvertPanel::blocks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Part(usize),
    Block(usize),
}

pub struct ConvertPanel {
    view: View,
    texts: PanelTexts,
    heights: NoteHeights,
    /// The width of each button text on one line, in the measure of `laid_in`.
    widths: HashMap<String, f32>,
    /// What the texts were measured in.
    laid_in: NoteSetting,
    width: f32,
    pub height: f32,
    /// Both before scrolling.
    parts: Vec<PartView>,
    blocks: Vec<Block>,
    content_h: f32,
    pub scroll: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Part,
    /// The focus ring only shows once the keyboard has been used.
    pub focus_visible: bool,
}

impl ConvertPanel {
    pub fn new(view: View, width: f32, height: f32, texts: PanelTexts) -> Self {
        let laid_in = (texts.setting)();
        let mut panel = ConvertPanel {
            view,
            texts,
            heights: NoteHeights::default(),
            widths: HashMap::new(),
            laid_in,
            width,
            height,
            parts: Vec::new(),
            blocks: Vec::new(),
            content_h: 0.0,
            scroll: 0.0,
            hot: None,
            pressed: None,
            focus: Part::Close,
            focus_visible: false,
        };
        panel.relayout();
        panel.focus = panel.first_focus();
        panel.scroll_to_focus();
        panel
    }

    /// Takes a new view of the session. The focus and the scroll stay, unless the phase changes
    /// or a folder is asked for, which takes the focus to the button that chooses it. Convert
    /// keeps the focus while it is greyed.
    pub fn update(&mut self, view: View) {
        if view == self.view && (self.texts.setting)() == self.laid_in {
            return;
        }
        let new_phase = discriminant(&view.phase) != discriminant(&self.view.phase);
        let asked = view.needs_folder && !self.view.needs_folder;
        let at = self.stops().iter().position(|p| *p == self.focus);
        self.view = view;
        self.relayout();
        if new_phase {
            self.scroll = 0.0;
            self.hot = None;
            self.pressed = None;
            self.focus = self.first_focus();
            self.scroll_to_focus();
        } else {
            let there = |part: &Part| self.parts.iter().any(|p| p.part == *part);
            self.hot = self.hot.filter(there);
            self.pressed = self.pressed.filter(there);
            let stops = self.stops();
            // Convert is greyed only for a while: elsewhere, Enter would do something else.
            let waits = self.focus == Part::Convert && there(&self.focus);
            if !waits && !stops.contains(&self.focus) {
                let near = at.unwrap_or(0).min(stops.len().saturating_sub(1));
                self.focus = stops.get(near).copied().unwrap_or(Part::Close);
            }
        }
        if asked {
            self.focus = Part::ChooseFolder;
            self.scroll_to_focus();
        }
        self.scroll_by(0.0);
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        self.height = height;
        if width != self.width || (self.texts.setting)() != self.laid_in {
            self.width = width;
            self.relayout();
        }
        self.scroll_by(0.0);
    }

    pub fn title(&self) -> &'static str {
        (self.texts.text)("convert_title")
    }

    /// Every part in Tab order, scrolled; the close button is fixed.
    pub fn parts(&self) -> Vec<PartView> {
        let mut parts = self.parts.clone();
        for p in &mut parts {
            if p.part != Part::Close {
                p.rect.y -= self.scroll;
            }
        }
        parts
    }

    /// What is drawn around the qualities that stand side by side, one for each kind of file,
    /// scrolled.
    pub fn frames(&self) -> Vec<Rect> {
        let parts = self.parts();
        [Kind::Audio, Kind::Picture, Kind::Video]
            .into_iter()
            .filter_map(|kind| {
                let mut row = parts
                    .iter()
                    .filter(|p| matches!(p.part, Part::Quality(k, _) if k == kind && p.joined));
                let first = row.next()?.rect;
                let right = row.fold(first.right(), |right, p| right.max(p.rect.right()));
                Some(Rect::new(first.x, first.y, right - first.x, first.h))
            })
            .collect()
    }

    /// What is only shown, from the top, scrolled.
    pub fn blocks(&self) -> Vec<Block> {
        let mut blocks = self.blocks.clone();
        for b in &mut blocks {
            b.rect.y -= self.scroll;
        }
        blocks
    }

    /// The close button, then everything else from the top, as a screen reader walks it.
    pub fn reading_order(&self) -> Vec<Item> {
        let at = |item: &Item| match *item {
            Item::Part(i) => self.parts.get(i).map(|p| (p.rect.y, p.rect.x)),
            Item::Block(i) => self.blocks.get(i).map(|b| (b.rect.y, b.rect.x)),
        };
        let parts = (0..self.parts.len()).map(Item::Part);
        let mut order: Vec<Item> = parts
            .chain((0..self.blocks.len()).map(Item::Block))
            .collect();
        order.sort_by(|a, b| {
            let close = |item: &Item| {
                matches!(*item, Item::Part(i) if self.parts.get(i).is_some_and(|p| p.part == Part::Close))
            };
            close(b)
                .cmp(&close(a))
                .then_with(|| at(a).partial_cmp(&at(b)).unwrap_or(std::cmp::Ordering::Equal))
        });
        order
    }

    /// The name of the list of failed files: the heading above it.
    pub fn failures_name(&self) -> &str {
        self.blocks
            .iter()
            .find(|b| b.id == BlockId::FailedHeading)
            .map_or_else(|| self.title(), |b| &b.text)
    }

    /// Gives the keyboard focus to a part, as a screen reader asks.
    pub fn focus_part(&mut self, part: Part) -> bool {
        if !self.stops().contains(&part) {
            return false;
        }
        self.focus = part;
        self.focus_visible = true;
        self.scroll_to_focus();
        true
    }

    /// The part under a point that takes a click there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        self.under(x, y)
            .filter(|&part| self.parts.iter().any(|p| p.part == part && p.enabled))
    }

    /// The part under a point, greyed or not.
    pub fn under(&self, x: f32, y: f32) -> Option<Part> {
        let in_content = in_viewport(y, self.height);
        self.parts
            .iter()
            .find(|p| match p.part {
                Part::Close => p.rect.contains(x, y),
                _ => in_content && p.rect.contains(x, y + self.scroll),
            })
            .map(|p| p.part)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.height).max(0.0)
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    /// Page Up, Page Down, Home and End.
    pub fn scroll_key(&mut self, key: Scroll) {
        let view = viewport_height(self.height);
        self.scroll = scroll_key_offset(self.scroll, key, view, self.max_scroll(), WHEEL_STEP);
    }

    /// Activates a part with the pointer. A part that cannot be used now does nothing.
    pub fn click(&mut self, part: Part) -> Outcome {
        if !self.parts.iter().any(|p| p.part == part && p.enabled) {
            return Outcome::None;
        }
        self.focus = part;
        self.focus_visible = false;
        match part {
            Part::Close => Outcome::Close,
            Part::AddFiles => Outcome::AddFiles,
            Part::AddFolder => Outcome::AddFolder,
            Part::Format(kind, i) => self
                .group(kind)
                .and_then(|group| group.formats.get(i))
                .map_or(Outcome::None, |&format| Outcome::Choose(kind, format)),
            Part::Quality(kind, i) => QUALITIES.get(i).map_or(Outcome::None, |&(quality, _)| {
                Outcome::Quality(kind, quality)
            }),
            Part::Beside => Outcome::Beside,
            Part::ChooseFolder => Outcome::ChooseFolder,
            Part::Convert => Outcome::Convert,
            Part::Cancel => Outcome::Cancel,
            Part::ShowFolder => match &self.view.phase {
                Phase::Done(summary) => summary
                    .made
                    .first()
                    .map_or(Outcome::None, |made| Outcome::ShowFolder(made.clone())),
                Phase::Choosing | Phase::Running(_) => Outcome::None,
            },
            Part::Again => Outcome::Again,
            Part::Failure(_) => Outcome::None,
        }
    }

    /// Whether a key is for the panel. Enter and Space are not while no part shows the focus, as
    /// after the panel was opened with the pointer: they keep what they do in the player.
    pub fn takes(&self, key: PanelKey) -> bool {
        key != PanelKey::Activate || self.focus_visible
    }

    /// Up, down and Tab walk through the parts; left and right choose the format or the quality
    /// beside the focused one.
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { backwards: true } | PanelKey::Up => self.move_focus(-1),
            PanelKey::Tab { .. } | PanelKey::Down => self.move_focus(1),
            PanelKey::Left | PanelKey::Right => {
                self.focus_visible = true;
                let step = |i: usize| match key {
                    PanelKey::Left => i.checked_sub(1),
                    _ => i.checked_add(1),
                };
                let next = match self.focus {
                    Part::Format(kind, i) => step(i).map(|i| Part::Format(kind, i)),
                    Part::Quality(kind, i) => step(i).map(|i| Part::Quality(kind, i)),
                    _ => None,
                };
                if let Some(next) = next {
                    let outcome = self.click(next);
                    self.focus_visible = true;
                    self.scroll_to_focus();
                    return outcome;
                }
            }
            PanelKey::Activate => {
                let outcome = self.click(self.focus);
                self.focus_visible = true;
                return outcome;
            }
        }
        Outcome::None
    }

    fn group(&self, kind: Kind) -> Option<&Group> {
        self.view.groups.iter().find(|group| group.kind == kind)
    }

    fn stops(&self) -> Vec<Part> {
        let usable = self.parts.iter().filter(|p| p.enabled);
        usable.map(|p| p.part).collect()
    }

    /// Never on Cancel: Enter pressed twice on Convert would stop the batch it started. Nor on
    /// Convert more after a cancel that left nothing: Enter pressed twice on Cancel would clear
    /// the summary.
    fn first_focus(&self) -> Part {
        let wanted: &[Part] = match &self.view.phase {
            _ if self.view.needs_folder => &[Part::ChooseFolder],
            Phase::Choosing => &[Part::AddFiles],
            Phase::Running(_) => &[],
            Phase::Done(summary) if summary.cancelled && summary.made.is_empty() => &[],
            Phase::Done(_) => &[Part::ShowFolder, Part::Again],
        };
        let there = |part: &&Part| self.parts.iter().any(|p| p.part == **part);
        wanted.iter().find(there).copied().unwrap_or(Part::Close)
    }

    fn move_focus(&mut self, delta: i32) {
        // From where the focus is, which may be a greyed Convert.
        let at = self.parts.iter().position(|p| p.part == self.focus);
        let (at, len) = (at.unwrap_or(0) as i32, self.parts.len() as i32);
        let next = (1..=len)
            .map(|k| &self.parts[(at + delta * k).rem_euclid(len) as usize])
            .find(|p| p.enabled);
        if let Some(next) = next {
            self.focus = next.part;
        }
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    fn scroll_to_focus(&mut self) {
        let stops = self.stops();
        let Some(p) = self.parts.iter().find(|p| p.part == self.focus) else {
            return;
        };
        let (top, bottom) = (p.rect.y, p.rect.bottom());
        if p.part == Part::Close {
            return;
        }
        // At the first and the last part, what is only shown before and after them comes too.
        let max = self.max_scroll();
        if stops.get(1) == Some(&p.part) && bottom <= self.height - BOTTOM_GAP {
            self.scroll = 0.0;
        } else if stops.last() == Some(&p.part) && top - max >= SETTINGS_HEADER_H {
            self.scroll = max;
        } else if top - self.scroll < SETTINGS_HEADER_H + FOCUS_ROOM {
            self.scroll = top - SETTINGS_HEADER_H - FOCUS_ROOM;
        } else if bottom - self.scroll > self.height - BOTTOM_GAP - FOCUS_ROOM {
            self.scroll = bottom - self.height + BOTTOM_GAP + FOCUS_ROOM;
        }
        self.scroll_by(0.0);
    }

    fn relayout(&mut self) {
        let setting = (self.texts.setting)();
        if setting != self.laid_in {
            self.widths.clear();
            self.laid_in = setting;
        }
        let mut page = Page {
            texts: &self.texts,
            heights: &mut self.heights,
            widths: &mut self.widths,
            setting: self.laid_in,
            width: (self.width - 2.0 * SETTINGS_PAD).max(0.0),
            y: SETTINGS_HEADER_H + FOCUS_ROOM,
            parts: Vec::new(),
            blocks: Vec::new(),
        };
        let close = page.text("pip_close");
        page.push(Part::Close, close_rect(self.width), close.clone(), close);
        match &self.view.phase {
            Phase::Choosing => page.choosing(&self.view),
            Phase::Running(progress) => page.running(progress),
            Phase::Done(summary) => page.done(summary, self.view.needs_folder),
        }
        self.content_h = page.y + BOTTOM_GAP;
        self.parts = page.parts;
        self.blocks = page.blocks;
    }
}

/// The panel being laid out, from the top.
struct Page<'a> {
    texts: &'a PanelTexts,
    heights: &'a mut NoteHeights,
    widths: &'a mut HashMap<String, f32>,
    setting: NoteSetting,
    /// Width of the content.
    width: f32,
    y: f32,
    parts: Vec<PartView>,
    blocks: Vec<Block>,
}

impl Page<'_> {
    fn text(&self, id: &'static str) -> String {
        (self.texts.text)(id).to_owned()
    }

    fn counted(&self, id: &'static str, count: usize) -> String {
        fill(&self.texts.text, id, &[("count", &count.to_string())])
    }

    /// The spoken names of the groups a part is in, then its own.
    fn spoken(&self, names: &[&str]) -> String {
        names.join((self.texts.text)("about_spoken_separator"))
    }

    /// The next rectangle `h` tall, as wide as the content.
    fn take(&mut self, h: f32) -> Rect {
        let rect = Rect::new(SETTINGS_PAD, self.y, self.width, h);
        self.y += h;
        rect
    }

    /// Adds a button and gives it back to be changed.
    fn push(
        &mut self,
        part: Part,
        rect: Rect,
        text: String,
        name: String,
    ) -> Option<&mut PartView> {
        self.parts.push(PartView {
            part,
            rect,
            text,
            detail: String::new(),
            name,
            selected: None,
            enabled: true,
            primary: false,
            joined: false,
        });
        self.parts.last_mut()
    }

    /// A button as wide as the content, with the space that follows it.
    fn button(&mut self, part: Part, id: &'static str) -> Option<&mut PartView> {
        let rect = self.take(SETTINGS_CONTROL_H);
        self.y += GAP;
        let text = self.text(id);
        self.push(part, rect, text.clone(), text)
    }

    fn block(&mut self, id: BlockId, kind: BlockKind, h: f32, text: String) {
        let rect = self.take(h);
        self.blocks.push(Block {
            id,
            kind,
            rect,
            text,
        });
    }

    fn measure(&mut self, text: &str) -> f32 {
        let (width, note_height) = (self.width, &self.texts.note_height);
        let height = self
            .heights
            .get(text, width, self.setting, || note_height(text, width));
        (height + 2.0).max(NOTE_MIN_H)
    }

    /// The narrowest a button with `text` on one line can be. The apps only say how tall a text
    /// is in a width, so the width is searched for.
    fn button_width(&mut self, text: &str) -> f32 {
        let note_height = &self.texts.note_height;
        let natural = *self.widths.entry(text.to_owned()).or_insert_with(|| {
            let line = note_height("x", UNWRAPPED_W);
            let (mut wraps, mut fits) = (0.0, UNWRAPPED_W);
            while fits - wraps > 1.0 {
                let mid = (wraps + fits) / 2.0;
                if note_height(text, mid) > line {
                    wraps = mid;
                } else {
                    fits = mid;
                }
            }
            fits
        });
        natural * BUTTON_SCALE + 2.0 * BUTTON_INSET
    }

    /// The widths of buttons side by side, `gap` apart: equal when every text fits that way,
    /// else each as wide as its own needs and an equal part of what is left. `None` when they do
    /// not fit on one line.
    fn share(&mut self, texts: &[String], gap: f32) -> Option<Vec<f32>> {
        let count = texts.len() as f32;
        let room = self.width - gap * (count - 1.0);
        let needs: Vec<f32> = texts.iter().map(|text| self.button_width(text)).collect();
        if needs.iter().all(|&need| need <= room / count) {
            return Some(vec![room / count; texts.len()]);
        }
        let left = room - needs.iter().sum::<f32>();
        (left >= 0.0).then(|| needs.iter().map(|need| need + left / count).collect())
    }

    /// Buttons on one line, or one under the other when their texts do not fit on one, with the
    /// space that follows them.
    fn row(&mut self, buttons: Vec<(Part, String, String)>, gap: f32) -> &mut [PartView] {
        let texts: Vec<String> = buttons.iter().map(|(_, text, _)| text.clone()).collect();
        let widths = self.share(&texts, gap);
        let (first, mut x) = (self.parts.len(), SETTINGS_PAD);
        for (i, (part, text, name)) in buttons.into_iter().enumerate() {
            let rect = match &widths {
                Some(widths) => {
                    let w = widths.get(i).copied().unwrap_or_default();
                    let rect = Rect::new(x, self.y, w, SETTINGS_CONTROL_H);
                    x += w + gap;
                    rect
                }
                None => {
                    let rect = self.take(SETTINGS_CONTROL_H);
                    self.y += GAP;
                    rect
                }
            };
            self.push(part, rect, text, name);
        }
        if widths.is_some() {
            self.y += SETTINGS_CONTROL_H + GAP;
        }
        &mut self.parts[first..]
    }

    fn note(&mut self, id: BlockId, kind: BlockKind, text: String) {
        let h = self.measure(&text);
        self.block(id, kind, h, text);
    }

    fn choosing(&mut self, view: &View) {
        let add = [
            (Part::AddFiles, "convert_add_files"),
            (Part::AddFolder, "convert_add_folder"),
        ];
        let add = add.map(|(part, id)| (part, self.text(id), self.text(id)));
        self.row(add.to_vec(), GAP);
        self.y += SECTION_GAP;
        if view.groups.is_empty() {
            let empty = self.text(if view.scanning {
                "convert_preparing"
            } else {
                "convert_empty"
            });
            self.note(BlockId::Empty, BlockKind::Note, empty);
            self.y += SECTION_GAP;
        }
        for group in &view.groups {
            self.group(group, view.ready);
            self.y += SECTION_GAP;
        }
        self.destination(&view.destination, view.needs_folder);
        self.losses(&view.warnings, BlockId::Warning);
        self.y += SECTION_GAP;
        // A greyed Convert says why.
        if view.scanning && !view.groups.is_empty() {
            let text = self.text("convert_preparing");
            self.note(BlockId::Preparing, BlockKind::Note, text);
        }
        if let Some(convert) = self.button(Part::Convert, "convert_start") {
            convert.enabled = view.ready && view.can_start;
            convert.primary = !view.needs_folder;
        }
    }

    /// `count` cells `h` tall, `columns` to a line.
    fn grid(
        &mut self,
        h: f32,
        columns: usize,
        count: usize,
        mut cell: impl FnMut(&mut Self, usize, Rect),
    ) {
        let w = ((self.width - GAP * (columns - 1) as f32) / columns as f32).max(0.0);
        for i in 0..count {
            let (line, column) = (i / columns, i % columns);
            let rect = Rect::new(
                SETTINGS_PAD + column as f32 * (w + GAP),
                self.y + line as f32 * (h + GAP),
                w,
                h,
            );
            cell(self, i, rect);
        }
        self.y += count.div_ceil(columns) as f32 * (h + GAP);
    }

    fn group(&mut self, group: &Group, ready: bool) {
        let id = match group.kind {
            Kind::Audio => "convert_audio",
            Kind::Picture => "convert_pictures",
            Kind::Video => "convert_videos",
        };
        let heading = self.counted(id, group.count);
        self.block(
            BlockId::Group(group.kind),
            BlockKind::Heading,
            HEADING_H,
            heading.clone(),
        );
        if !ready || group.waiting {
            let text = self.text("convert_preparing");
            self.note(BlockId::GroupNote(group.kind), BlockKind::Note, text);
            return;
        }
        if group.formats.is_empty() {
            let text = self.text("convert_nothing_to_write");
            self.note(BlockId::GroupNote(group.kind), BlockKind::Note, text);
            return;
        }
        // The audio formats of a video give only its sound.
        let audio = Format::all_for(Kind::Audio);
        let sound = |format: &Format| group.kind == Kind::Video && audio.contains(format);
        let (only_sound, rest): (Vec<_>, Vec<_>) = group
            .formats
            .iter()
            .copied()
            .enumerate()
            .partition(|(_, format)| sound(format));
        self.formats(group, &rest, &[&heading]);
        if !only_sound.is_empty() {
            let label = self.text("convert_sound_only");
            let id = BlockId::SoundOnly(group.kind);
            self.block(id, BlockKind::Line, LINE_H, label.clone());
            self.formats(group, &only_sound, &[&heading, &label]);
        }
        if group.choice.format.has_quality(group.kind) {
            self.quality(group, &heading);
        }
        if group.copied > 0 {
            let text = self.counted("convert_copied", group.copied);
            self.note(BlockId::Copied, BlockKind::Note, text);
        }
    }

    fn quality(&mut self, group: &Group, heading: &str) {
        let label = self.text("convert_quality");
        let id = BlockId::Quality(group.kind);
        self.block(id, BlockKind::Line, LINE_H, label.clone());
        let buttons = QUALITIES
            .iter()
            .enumerate()
            .map(|(i, &(_, id))| {
                let text = self.text(id);
                let name = self.spoken(&[heading, &label, &text]);
                (Part::Quality(group.kind, i), text, name)
            })
            .collect();
        let row = self.row(buttons, 0.0);
        let side_by_side = row.windows(2).all(|two| two[0].rect.y == two[1].rect.y);
        for (part, (quality, _)) in row.iter_mut().zip(QUALITIES) {
            part.selected = Some(group.choice.quality == quality);
            part.joined = side_by_side;
        }
    }

    /// A line for each loss. Two that are said with the same words are one line, of the files of
    /// both: no file has both, as one is of songs and videos and the other of pictures.
    fn losses(&mut self, losses: &[Warning], id: fn(Loss) -> BlockId) {
        let mut lines: Vec<(Loss, String, usize)> = Vec::new();
        for &Warning { loss, files } in losses {
            let words = self.text(loss_id(loss));
            match lines.iter_mut().find(|(_, said, _)| *said == words) {
                Some((.., sum)) => *sum += files,
                None => lines.push((loss, words, files)),
            }
        }
        for (loss, _, files) in lines {
            let text = self.counted(loss_id(loss), files);
            self.note(id(loss), BlockKind::Warning, text);
        }
    }

    /// The buttons of some formats of a group, each with its place in the group.
    fn formats(&mut self, group: &Group, formats: &[(usize, Format)], groups: &[&str]) {
        let columns = ((self.width + GAP) / (FORMAT_MIN_W + GAP)).max(1.0) as usize;
        self.grid(FORMAT_H, columns, formats.len(), |page, at, rect| {
            let (i, format) = formats[at];
            let name = page.spoken(&[groups, &[format.label()]].concat());
            let part = Part::Format(group.kind, i);
            if let Some(part) = page.push(part, rect, format.label().to_owned(), name) {
                part.selected = Some(group.choice.format == format);
            }
        });
    }

    fn destination(&mut self, destination: &Destination, needs_folder: bool) {
        let label = self.text("convert_save_in");
        self.block(
            BlockId::SaveIn,
            BlockKind::Heading,
            HEADING_H,
            label.clone(),
        );
        let folder = match destination {
            Destination::Beside => None,
            Destination::Folder(folder) => Some(folder.display().to_string()),
        };
        let beside = self.text("convert_beside");
        let name = self.spoken(&[&label, &beside]);
        let rect = self.take(SETTINGS_CONTROL_H);
        if let Some(part) = self.push(Part::Beside, rect, beside, name) {
            part.selected = Some(folder.is_none());
        }
        self.y += GAP;
        let choose = self.text("convert_choose_folder");
        let mut names = vec![label.as_str(), choose.as_str()];
        names.extend(folder.as_deref());
        let name = self.spoken(&names);
        let rect = self.take(SETTINGS_CONTROL_H);
        if let Some(part) = self.push(Part::ChooseFolder, rect, choose, name) {
            part.selected = Some(folder.is_some());
            part.primary = needs_folder;
        }
        self.y += GAP;
        if let Some(folder) = folder {
            self.block(BlockId::Folder, BlockKind::Path, NOTE_MIN_H, folder);
        }
        if needs_folder {
            let text = self.text("convert_cannot_write");
            self.note(BlockId::CannotWrite, BlockKind::Warning, text);
        }
    }

    fn running(&mut self, progress: &Progress) {
        let values = [
            ("done", progress.done.to_string()),
            ("total", progress.total.to_string()),
        ];
        let values = values.each_ref().map(|(k, v)| (*k, v.as_str()));
        let text = fill(&self.texts.text, "convert_progress", &values);
        self.block(BlockId::Count, BlockKind::Line, LINE_H, text.clone());
        self.y += GAP;
        let bar = BlockKind::Progress(progress.share);
        self.block(BlockId::Progress, bar, BAR_H, text);
        self.y += GAP;
        let current = progress
            .current
            .as_deref()
            .map_or_else(String::new, name_of);
        self.block(BlockId::Current, BlockKind::Line, NOTE_MIN_H, current);
        self.y += SECTION_GAP;
        self.button(Part::Cancel, "setup_cancel");
    }

    /// The buttons come before the list of failures, which may be long.
    fn done(&mut self, summary: &Summary, needs_folder: bool) {
        let full = summary.failed.iter().any(|(_, f)| *f == Failure::DiskFull);
        if full {
            let text = self.text("convert_disk_full");
            self.note(BlockId::DiskFull, BlockKind::Warning, text);
        }
        let made = self.counted("convert_done", summary.made.len());
        self.note(BlockId::Made, BlockKind::Note, made);
        for (what, id, count) in [
            (BlockId::Skipped, "convert_skipped", summary.skipped),
            (
                BlockId::NotSmaller,
                "convert_not_smaller",
                summary.not_smaller,
            ),
            (
                BlockId::WithoutCard,
                "convert_without_card",
                summary.without_card,
            ),
            (BlockId::Left, "convert_left", summary.left),
        ] {
            if count > 0 {
                let text = self.counted(id, count);
                self.note(what, BlockKind::Note, text);
            }
        }
        // What was warned of before the start, and what only the batch found out.
        let mut lost = Vec::new();
        for &(_, loss) in &summary.lost {
            Warning::count(&mut lost, loss);
        }
        self.losses(&lost, BlockId::Lost);
        self.y += SECTION_GAP;
        if needs_folder {
            let text = self.text("convert_cannot_write");
            self.note(BlockId::CannotWrite, BlockKind::Warning, text);
            if let Some(choose) = self.button(Part::ChooseFolder, "convert_choose_folder") {
                choose.primary = true;
            }
        }
        if !summary.made.is_empty()
            && let Some(show) = self.button(Part::ShowFolder, "convert_show_folder")
        {
            show.primary = !needs_folder;
        }
        self.button(Part::Again, "convert_again");
        if summary.failed.is_empty() {
            return;
        }
        self.y += SECTION_GAP;
        let heading = self.counted("convert_failed", summary.failed.len());
        let id = BlockId::FailedHeading;
        self.block(id, BlockKind::Heading, HEADING_H, heading);
        for (i, (path, failure)) in summary.failed.iter().take(FAILURES_SHOWN).enumerate() {
            let file = name_of(path);
            // A full disk has been said once, above.
            let reason = match failure {
                Failure::DiskFull => String::new(),
                _ => self.text(failure_id(failure)),
            };
            let (h, name) = if reason.is_empty() {
                let full = self.text(failure_id(failure));
                (LINE_H, self.spoken(&[&file, &full]))
            } else {
                let h = LINE_H + self.measure(&reason);
                (h, self.spoken(&[&file, &reason]))
            };
            let rect = self.take(h);
            if let Some(part) = self.push(Part::Failure(i), rect, file, name) {
                part.detail = reason;
            }
            self.y += GAP;
        }
        if let Some(more) = summary.failed.len().checked_sub(FAILURES_SHOWN)
            && more > 0
        {
            let text = self.counted("convert_more", more);
            self.note(BlockId::More, BlockKind::Note, text);
        }
    }
}

/// The notice that a batch ended, or did not start, while the panel was closed, and whether
/// something went wrong.
pub fn finished_notice(
    notice: Notice,
    text: &dyn Fn(&'static str) -> &'static str,
) -> (String, bool) {
    let (made, failed) = match notice {
        Notice::Finished { made, failed } => (made, failed),
        Notice::CannotWrite => return (text("convert_cannot_write").to_owned(), true),
    };
    let mut said = fill(text, "convert_done", &[("count", &made.to_string())]);
    if failed > 0 {
        said.push_str(" · ");
        said.push_str(&fill(
            text,
            "convert_failed",
            &[("count", &failed.to_string())],
        ));
    }
    (said, failed > 0)
}

/// How long a wake-up of the session waits, when the session was last taken in less than a frame
/// before.
pub fn frame_wait(drawn: Option<Instant>, now: Instant) -> Option<Duration> {
    let since = now.saturating_duration_since(drawn?);
    (since < FRAME).then(|| FRAME - since)
}

/// `path` shortened in its middle until it `fits` a line: the name of the folder, at its end,
/// stays whole while there is room for it.
pub fn cut_path(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    let separator = |c: &char| matches!(c, '/' | '\\');
    let end = chars
        .iter()
        .rposition(|c| !separator(c))
        .map_or(0, |i| i + 1);
    let tail = chars[..end].iter().rposition(separator).unwrap_or(0);
    let join =
        |head: &[char], tail: &[char]| head.iter().chain(&['…']).chain(tail).collect::<String>();
    // The longest start that fits before the last name.
    if tail > 0 {
        let with = |n: usize| join(&chars[..n], &chars[tail..]);
        if fits(&with(0)) {
            return with(longest(tail, |n| fits(&with(n))));
        }
    }
    let name = &chars[(tail + usize::from(tail > 0)).min(end)..end];
    let with = |n: usize| join(&name[..n.div_ceil(2)], &name[name.len() - n / 2..]);
    with(longest(name.len().saturating_sub(1), |n| fits(&with(n))))
}

/// The largest `n` up to `max` that `fits`, which holds up to some point; 0 when none does.
fn longest(max: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut yes, mut no) = (0, max + 1);
    while no - yes > 1 {
        let mid = (yes + no) / 2;
        if fits(mid) {
            yes = mid;
        } else {
            no = mid;
        }
    }
    yes
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
