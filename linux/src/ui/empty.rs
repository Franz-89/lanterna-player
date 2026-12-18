//! The empty state: the amber lantern, the app name, a hint and the "open file" button, shown
//! while no video is open (the same picture and proportions as windows/src/ui/empty.rs). With
//! files to continue the lantern gives way to "Continue watching": up to five rows with a
//! thumbnail, the name and the progress, as many as fit in the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use lanterna_core::RecentEntry;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::layer;
use super::layout::Rect;
use super::model::Icon;
use super::paint::{Align, Cache, Font, Painter};
use crate::recent::{self, progress, recent_name};
use crate::strings;
use crate::theme::{self, Color};

// Vertical layout, in dip, of the start screen with Continue watching: the title, the Open button
// right under it, then the heading and the rows.
const TITLE_H: f32 = 38.0;
const BUTTON_Y: f32 = 46.0;
const BUTTON_H: f32 = 36.0;
const HEADING_Y: f32 = 106.0;
const HEADING_H: f32 = 21.0;
const ROWS_Y: f32 = 134.0;
const ROW_PITCH: f32 = 46.0;
const BOTTOM_PAD: f32 = 6.0;

/// How many of `entries` rows fit in a window of this size; 0 shows the plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    let room = client.1 - 16.0 - ROWS_Y - BOTTOM_PAD;
    if room < ROW_PITCH {
        0
    } else {
        entries.min((room / ROW_PITCH) as usize)
    }
}

/// Where everything of the start screen with Continue watching sits in a window of `w` x `h`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentLayout {
    pub block: Rect,
    pub name: Rect,
    pub heading: Rect,
    pub button: Rect,
    pub rows: Vec<Rect>,
}

/// The block of `entries` rows (already limited by [`visible_rows`]) centred in the window.
pub fn recent_layout(w: f32, h: f32, entries: usize) -> Option<RecentLayout> {
    if entries == 0 {
        return None;
    }
    let width = theme::EMPTY_W.min((w - 20.0).max(1.0));
    let height = ROWS_Y + entries as f32 * ROW_PITCH + BOTTOM_PAD;
    let (x, y) = (((w - width) / 2.0).round(), ((h - height) / 2.0).round());
    let button_w = theme::EMPTY_BUTTON_W.min(width);
    Some(RecentLayout {
        block: Rect::new(x, y, width, height),
        name: Rect::new(x, y, width, TITLE_H),
        heading: Rect::new(x + 12.0, y + HEADING_Y, width - 24.0, HEADING_H),
        button: Rect::new(
            x + (width - button_w) / 2.0,
            y + BUTTON_Y,
            button_w,
            BUTTON_H,
        ),
        rows: (0..entries)
            .map(|i| {
                Rect::new(
                    x + 8.0,
                    y + ROWS_Y + i as f32 * ROW_PITCH,
                    (width - 16.0).max(1.0),
                    ROW_PITCH - 4.0,
                )
            })
            .collect(),
    })
}

/// Where everything of the empty state sits in a window of `w` x `h`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// Top left of the lantern picture and its scale about its centre.
    pub lantern: (f32, f32),
    pub lantern_scale: f32,
    pub name: Rect,
    pub hint: Rect,
    pub button: Rect,
}

/// The 448 x 320 block is centred in the window. The lantern shrinks (to 55 %) in a short window,
/// so the lens stays under room for an error message above it; the button never moves alone.
pub fn layout(w: f32, h: f32) -> Layout {
    let (bx, by) = (
        ((w - theme::EMPTY_W) / 2.0).round(),
        ((h - theme::EMPTY_H) / 2.0).round(),
    );
    let g = theme::LANTERN_SIZE;
    let (base, top) = (theme::LANTERN_BASE, theme::LANTERN_TOP);
    let k = ((by + base - theme::OSD_PILL_H - 16.0) / (base - top)).clamp(0.55, 1.0);
    Layout {
        lantern: (
            ((w - g) / 2.0).round(),
            (by + (base - g / 2.0) * (1.0 - k)).round(),
        ),
        lantern_scale: k,
        name: Rect::new(bx, by + 142.0, theme::EMPTY_W, 48.0),
        hint: Rect::new(bx + 16.0, by + 190.0, theme::EMPTY_W - 32.0, 26.0),
        button: Rect::new(
            bx + (theme::EMPTY_W - theme::EMPTY_BUTTON_W) / 2.0,
            by + theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0,
            theme::EMPTY_BUTTON_W,
            theme::EMPTY_BUTTON_H,
        ),
    }
}

/// Top of the message pill while the empty state shows: above the lantern, even in a short window;
/// above the title when `rows` rows of Continue watching take the lantern's place.
pub fn osd_top(h: f32, header_visible: bool, rows: usize) -> f32 {
    let normal = if header_visible {
        layer::OSD_TOP_UNDER_HEADER
    } else {
        theme::OSD_TOP
    };
    let above = if rows == 0 {
        (h - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP
    } else {
        ((h - (ROWS_Y + rows as f32 * ROW_PITCH + BOTTOM_PAD)) / 2.0).round()
    };
    normal.min(above - theme::OSD_PILL_H - 8.0).max(6.0)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Empty {
        pub cache: RefCell<Cache>,
        /// Hover amount 0..1, moving towards `hover_goal`.
        pub hover: Cell<f32>,
        pub hover_goal: Cell<f32>,
        pub pressed: Cell<bool>,
        /// No video is open (the state wants to be seen).
        pub shown: Cell<bool>,
        /// The window has done its first paint (see `Empty::reveal`).
        pub revealed: Cell<bool>,
        pub ticking: Cell<bool>,
        pub last_tick: Cell<Option<Instant>>,
        pub on_open: RefCell<Option<Rc<dyn Fn()>>>,
        /// The rows of Continue watching, newest first (all of them: the window shows what fits).
        pub entries: RefCell<Vec<RecentEntry>>,
        pub images: RefCell<HashMap<(PathBuf, u64), gdk::Texture>>,
        pub hover_row: Cell<Option<usize>>,
        pub pressed_row: Cell<Option<usize>>,
        /// The part with the keyboard focus: 0 is the button, `n` the row `n - 1`.
        pub focus_item: Cell<usize>,
        pub on_open_recent: RefCell<Option<OpenRecent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Empty {
        const NAME: &'static str = "LanternaEmptyState";
        type Type = super::Empty;
        type ParentType = gtk::Widget;
        // Re-implemented over the widget's own, for the bounds of the button.
        type Interfaces = (gtk::Accessible,);

        fn class_init(klass: &mut Self::Class) {
            // To a screen reader the empty state is its button ("Apri file", as on Windows); the
            // action lets assistive technology press it as Space and Enter do.
            klass.set_accessible_role(gtk::AccessibleRole::Button);
            klass.install_action("empty.open", None, |this, _, _| this.activate_open());
        }
    }

    impl ObjectImpl for Empty {}

    impl AccessibleImpl for Empty {
        /// The button, not the whole area the empty state covers.
        fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
            let (x, y, _, _) = self.parent_bounds()?;
            let r = self.obj().focused_rect();
            Some((
                x + r.x.round() as i32,
                y + r.y.round() as i32,
                r.w.round() as i32,
                r.h.round() as i32,
            ))
        }
    }

    impl WidgetImpl for Empty {
        /// Only the button and the rows take the pointer; elsewhere the window behaves as without
        /// the layer.
        fn contains(&self, x: f64, y: f64) -> bool {
            self.obj().part_at(x as f32, y as f32).is_some()
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let widget: &gtk::Widget = obj.upcast_ref();
            let p = Painter::new(snapshot, widget, &self.cache);
            // Opaque black, so nothing of a video that just ended shows through.
            p.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, Color::black(1.0));
            let rows = self.shown_rows();
            if let Some(recent) = recent_layout(w, h, rows.len()) {
                self.draw_recent(&p, &recent, &rows);
                return;
            }
            let l = layout(w, h);
            let g = theme::LANTERN_SIZE;
            snapshot.save();
            p.translate(l.lantern.0 + g / 2.0, l.lantern.1 + g / 2.0);
            snapshot.scale(l.lantern_scale, l.lantern_scale);
            p.translate(-g / 2.0, -g / 2.0);
            p.lantern(Rect::new(0.0, 0.0, g, g));
            snapshot.restore();
            p.text(
                strings::app_name(),
                l.name,
                Align::Center,
                Font::EMPTY_NAME,
                theme::TEXT,
            );
            p.text(
                strings::empty_hint(),
                l.hint,
                Align::Center,
                Font::EMPTY_HINT,
                theme::TEXT_DIM,
            );
            self.draw_button(&p, l.button, self.focus_item.get() == 0);
        }
    }

    impl Empty {
        /// The rows that fit in the window now.
        pub fn shown_rows(&self) -> Vec<RecentEntry> {
            let obj = self.obj();
            let entries = self.entries.borrow();
            let n = visible_rows((obj.width() as f32, obj.height() as f32), entries.len());
            entries[..n].to_vec()
        }

        fn draw_recent(&self, p: &Painter, l: &RecentLayout, rows: &[RecentEntry]) {
            p.text(
                strings::app_name(),
                l.name,
                Align::Center,
                Font::EMPTY_NAME,
                theme::TEXT,
            );
            p.text(
                strings::continue_watching(),
                l.heading,
                Align::Left,
                Font::BODY,
                theme::TEXT_DIM,
            );
            let keyboard = self.obj().has_visible_focus();
            let focus = self.focus_item.get();
            let images = self.images.borrow();
            for (i, (r, entry)) in l.rows.iter().zip(rows).enumerate() {
                let bg = if self.pressed_row.get() == Some(i) {
                    theme::PRESSED_BG
                } else if self.hover_row.get() == Some(i) {
                    theme::HOVER_BG
                } else {
                    theme::BUTTON_BG
                };
                p.fill_rrect(*r, 6.0, bg);
                if keyboard && focus == i + 1 {
                    p.focus(*r, 6.0);
                }
                let thumb_h = (r.h - 6.0).max(1.0);
                let thumb = Rect::new(r.x + 4.0, r.y + 3.0, thumb_h * 16.0 / 9.0, thumb_h);
                p.fill_rrect(thumb, 4.0, theme::THUMB_PLACEHOLDER);
                if let Some(texture) = images.get(&recent::thumb_key(entry)) {
                    p.image(texture, fit(thumb, texture), 4.0);
                }
                let x = thumb.right() + 10.0;
                let width = (r.right() - x - 10.0).max(1.0);
                p.text(
                    &recent_name(&entry.path),
                    Rect::new(x, r.y, width, (r.h - 4.0).max(1.0)),
                    Align::Left,
                    Font::BODY,
                    theme::TEXT,
                );
                let bar = Rect::new(x, r.y + r.h - 5.0, width, 2.0);
                p.fill_rrect(bar, 1.0, theme::SLIDER_REST);
                let fraction = recent::progress(entry);
                if fraction > 0.0 {
                    p.fill_rrect(
                        Rect::new(bar.x, bar.y, bar.w * fraction, bar.h),
                        1.0,
                        theme::WARM,
                    );
                }
            }
            self.draw_button(p, l.button, keyboard && focus == 0);
        }

        fn draw_button(&self, p: &Painter, r: Rect, focused: bool) {
            let face = if self.pressed.get() {
                r.inflate(-2.0, -1.0)
            } else {
                r
            };
            p.face(face);
            let hover = self.hover.get();
            if hover > 0.0 && !self.pressed.get() {
                p.fill_rrect(face, face.h / 2.0, Color::white(0.20 * hover));
            }
            let label_w = p.measure(strings::open_file(), Font::BUTTON);
            let x = r.center().0 - (label_w + 26.0) / 2.0;
            p.icon(
                Icon::Folder,
                x + 9.0,
                r.center().1,
                theme::ICON_SIZE,
                theme::INK,
            );
            p.text(
                strings::open_file(),
                Rect::new(x + 24.0, r.y, label_w + 4.0, r.h),
                Align::Left,
                Font::BUTTON,
                theme::INK,
            );
            if focused && self.obj().has_visible_focus() {
                p.focus(r, r.h / 2.0);
            }
        }
    }
}

glib::wrapper! {
    pub struct Empty(ObjectSubclass<imp::Empty>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Empty {
    pub fn new() -> Empty {
        let empty: Empty = glib::Object::new();
        empty.set_hexpand(true);
        empty.set_vexpand(true);
        empty.set_focusable(true);
        empty.set_can_focus(true);
        empty.update_property(&[gtk::accessible::Property::Label(strings::open_file())]);
        empty.connect_controllers();
        empty
    }

    /// Applies the interface language: the accessible name, and the redraw of the texts.
    pub fn relabel(&self) {
        self.sync_accessible_name();
        self.queue_draw();
    }

    /// Shows or hides the empty state (it is shown while no video is open).
    pub fn set_shown(&self, shown: bool) {
        self.imp().shown.set(shown);
        self.sync_visibility();
    }

    pub fn is_shown(&self) -> bool {
        self.imp().shown.get()
    }

    /// Lets the empty state appear. The window's first paint goes without it (it costs about
    /// 150 ms in the VM, for the lantern picture and the fonts); a black window shows meanwhile.
    pub fn reveal(&self) {
        self.imp().revealed.set(true);
        self.sync_visibility();
    }

    fn sync_visibility(&self) {
        let imp = self.imp();
        self.set_visible(imp.shown.get() && imp.revealed.get());
    }

    /// What the button does when activated.
    pub fn set_on_open(&self, on_open: impl Fn() + 'static) {
        *self.imp().on_open.borrow_mut() = Some(Rc::new(on_open));
    }

    /// Where everything sits now.
    fn recent_now(&self) -> Option<RecentLayout> {
        let rows = visible_rows(
            (self.width() as f32, self.height() as f32),
            self.imp().entries.borrow().len(),
        );
        recent_layout(self.width() as f32, self.height() as f32, rows)
    }

    fn button_rect(&self) -> Rect {
        match self.recent_now() {
            Some(l) => l.button,
            None => layout(self.width() as f32, self.height() as f32).button,
        }
    }

    /// The button or the row at a point of the widget.
    fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        if self.button_rect().contains(x, y) {
            return Some(Part::Button);
        }
        self.recent_now()?
            .rows
            .iter()
            .position(|r| r.contains(x, y))
            .map(Part::Row)
    }

    /// The part with the keyboard focus (the button when that row is not shown any more).
    fn focused_rect(&self) -> Rect {
        let item = self.imp().focus_item.get();
        match (item, self.recent_now()) {
            (n, Some(l)) if n > 0 => l.rows.get(n - 1).copied().unwrap_or(l.button),
            _ => self.button_rect(),
        }
    }

    fn activate_open(&self) {
        let open = self.imp().on_open.borrow().clone();
        if let Some(open) = open {
            open();
        }
    }

    fn activate_row(&self, index: usize) {
        let entry = self.imp().shown_rows().get(index).cloned();
        let open = self.imp().on_open_recent.borrow().clone();
        if let (Some(entry), Some(open)) = (entry, open) {
            open(entry);
        }
    }

    fn activate_part(&self, part: Part) {
        match part {
            Part::Button => self.activate_open(),
            Part::Row(i) => self.activate_row(i),
        }
    }

    /// Space and Enter: what the part with the focus does.
    fn activate_focus(&self) {
        match self.imp().focus_item.get() {
            0 => self.activate_open(),
            n => self.activate_row(n - 1),
        }
    }

    /// What choosing a row does.
    pub fn set_on_open_recent(&self, open: impl Fn(RecentEntry) + 'static) {
        *self.imp().on_open_recent.borrow_mut() = Some(Rc::new(open));
    }

    /// Takes the rows of Continue watching.
    pub fn set_recent(&self, entries: Vec<RecentEntry>) {
        let imp = self.imp();
        if *imp.entries.borrow() == entries {
            return;
        }
        let same_files = imp
            .entries
            .borrow()
            .iter()
            .map(|e| &e.path)
            .eq(entries.iter().map(|e| &e.path));
        imp.hover_row.set(None);
        imp.pressed_row.set(None);
        if !same_files {
            imp.focus_item.set(0);
            self.sync_accessible_name();
        }
        imp.images
            .borrow_mut()
            .retain(|key, _| entries.iter().any(|e| recent::thumb_key(e) == *key));
        *imp.entries.borrow_mut() = entries;
        self.queue_draw();
    }

    /// The thumbnails still to produce, as `(file, position)`.
    pub fn missing_images(&self) -> Vec<(PathBuf, f64)> {
        let imp = self.imp();
        let images = imp.images.borrow();
        imp.entries
            .borrow()
            .iter()
            .filter(|e| !images.contains_key(&recent::thumb_key(e)))
            .map(|e| (e.path.clone(), recent::resume_position(e).unwrap_or(0.0)))
            .collect()
    }

    /// Thumbnails that arrived: by file and the position they show.
    pub fn set_recent_images(&self, images: Vec<(PathBuf, f64, gdk::Texture)>) {
        let imp = self.imp();
        let wanted: Vec<_> = imp.entries.borrow().iter().map(recent::thumb_key).collect();
        imp.images.borrow_mut().extend(
            images
                .into_iter()
                .map(|(path, position, texture)| ((path, position.to_bits()), texture))
                .filter(|(key, _)| wanted.contains(key)),
        );
        self.queue_draw();
    }

    /// The rows of Continue watching that fit, and how many.
    pub fn visible_row_count(&self) -> usize {
        self.imp().shown_rows().len()
    }

    /// Tab and Shift+Tab: the focus ring goes from the button to the rows and round again.
    pub fn move_focus(&self, backwards: bool) {
        let imp = self.imp();
        let parts = 1 + imp.shown_rows().len();
        let next = if !self.has_focus() {
            if backwards { parts - 1 } else { 0 }
        } else if backwards {
            (imp.focus_item.get() + parts - 1) % parts
        } else {
            (imp.focus_item.get() + 1) % parts
        };
        imp.focus_item.set(next);
        self.grab_focus();
        self.sync_accessible_name();
        self.queue_draw();
    }

    /// Up and Down: from the button to the first row, and from row to row; the ends do not wrap.
    fn step_focus(&self, down: bool) {
        let imp = self.imp();
        let last = imp.shown_rows().len();
        let now = imp.focus_item.get();
        let next = if down {
            (now + 1).min(last)
        } else {
            now.saturating_sub(1)
        };
        if next != now || !self.has_focus() {
            imp.focus_item.set(next);
            self.grab_focus();
            self.sync_accessible_name();
            self.queue_draw();
        }
    }

    /// The accessible name follows the part with the focus: "Open file" or the name of the row.
    fn sync_accessible_name(&self) {
        let imp = self.imp();
        let name = match imp.focus_item.get() {
            0 => strings::open_file().to_owned(),
            n => imp
                .shown_rows()
                .get(n - 1)
                .map_or_else(|| strings::open_file().to_owned(), row_name),
        };
        self.update_property(&[gtk::accessible::Property::Label(&name)]);
    }

    fn connect_controllers(&self) {
        let weak = self.downgrade();
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter({
            let weak = weak.clone();
            move |_, x, y| hover_at(&weak, x as f32, y as f32)
        });
        motion.connect_motion({
            let weak = weak.clone();
            move |_, x, y| hover_at(&weak, x as f32, y as f32)
        });
        motion.connect_leave({
            let weak = weak.clone();
            move |_| {
                set_goal(&weak, 0.0);
                if let Some(this) = weak.upgrade() {
                    this.imp().hover_row.set(None);
                    this.queue_draw();
                }
            }
        });
        self.add_controller(motion);

        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_PRIMARY);
        click.connect_pressed({
            let weak = weak.clone();
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(this) = weak.upgrade() {
                    let imp = this.imp();
                    match this.part_at(x as f32, y as f32) {
                        Some(Part::Button) => imp.pressed.set(true),
                        Some(Part::Row(i)) => imp.pressed_row.set(Some(i)),
                        None => {}
                    }
                    this.queue_draw();
                }
            }
        });
        click.connect_released({
            let weak = weak.clone();
            move |_, _, x, y| {
                if let Some(this) = weak.upgrade() {
                    let imp = this.imp();
                    let went_down = if imp.pressed.replace(false) {
                        Some(Part::Button)
                    } else {
                        imp.pressed_row.take().map(Part::Row)
                    };
                    this.queue_draw();
                    // Only when released over the part it went down on.
                    if let Some(part) =
                        went_down.filter(|p| this.part_at(x as f32, y as f32) == Some(*p))
                    {
                        this.activate_part(part);
                    }
                }
            }
        });
        click.connect_stopped({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.imp().pressed.set(false);
                    this.imp().pressed_row.set(None);
                    this.queue_draw();
                }
            }
        });
        self.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, state| {
                use gtk::gdk::Key;
                let plain = !state.intersects(
                    gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK,
                );
                if plain && matches!(key, Key::Up | Key::Down | Key::KP_Up | Key::KP_Down) {
                    if let Some(this) = weak.upgrade() {
                        this.step_focus(matches!(key, Key::Down | Key::KP_Down));
                    }
                    return glib::Propagation::Stop;
                }
                if plain && matches!(key, Key::Return | Key::KP_Enter | Key::space) {
                    if let Some(this) = weak.upgrade() {
                        this.activate_focus();
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        self.add_controller(keys);
        self.connect_has_focus_notify(|this| this.queue_draw());
    }
}

/// `texture` scaled to sit inside `r`, centred, keeping its proportions (a cover is square).
fn fit(r: Rect, texture: &gdk::Texture) -> Rect {
    let (tw, th) = (
        texture.width().max(1) as f32,
        texture.height().max(1) as f32,
    );
    let k = (r.w / tw).min(r.h / th);
    let (w, h) = (tw * k, th * k);
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

/// What a screen reader says for a row: the file's name and how far in it is ("film.mkv, 42 %").
fn row_name(entry: &RecentEntry) -> String {
    format!(
        "{}, {} %",
        recent_name(&entry.path),
        (progress(entry) * 100.0).round() as u32
    )
}

/// What choosing a row of Continue watching does.
type OpenRecent = Rc<dyn Fn(RecentEntry)>;

/// A part of the start screen the pointer or the keyboard can reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Button,
    Row(usize),
}

/// The pointer is at `(x, y)`: the button lights up over it, and a row over it.
fn hover_at(weak: &glib::WeakRef<Empty>, x: f32, y: f32) {
    let Some(this) = weak.upgrade() else { return };
    let part = this.part_at(x, y);
    let row = match part {
        Some(Part::Row(i)) => Some(i),
        _ => None,
    };
    if this.imp().hover_row.replace(row) != row {
        this.queue_draw();
    }
    set_goal(weak, if part == Some(Part::Button) { 1.0 } else { 0.0 });
}

/// Moves the hover amount towards `goal` over `theme::HOVER_ANIM`, from the frame clock.
fn set_goal(weak: &glib::WeakRef<Empty>, goal: f32) {
    let Some(this) = weak.upgrade() else { return };
    let imp = this.imp();
    imp.hover_goal.set(goal);
    if imp.ticking.replace(true) {
        return;
    }
    imp.last_tick.set(None);
    this.add_tick_callback(|this, _| {
        let imp = this.imp();
        let now = Instant::now();
        let dt = imp
            .last_tick
            .replace(Some(now))
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let step = dt / theme::HOVER_ANIM.as_secs_f32();
        let (v, goal) = (imp.hover.get(), imp.hover_goal.get());
        let v = if v < goal {
            (v + step).min(goal)
        } else {
            (v - step).max(goal)
        };
        imp.hover.set(v);
        this.queue_draw();
        if v == goal {
            imp.ticking.set(false);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_is_centred_and_the_lantern_full_size_in_a_tall_window() {
        let l = layout(1280.0, 720.0);
        assert_eq!(l.lantern_scale, 1.0);
        assert_eq!(l.lantern, (528.0, 200.0));
        assert_eq!(l.button.x, 1280.0 / 2.0 - 77.0);
        assert_eq!(l.button.y, 200.0 + 236.0);
    }

    #[test]
    fn the_lantern_shrinks_but_not_below_55_percent_in_a_short_window() {
        let l = layout(480.0, 270.0);
        assert!((l.lantern_scale - 0.55).abs() < 0.01, "{}", l.lantern_scale);
        assert!(layout(480.0, 100.0).lantern_scale >= 0.55);
        assert!(l.button.bottom() <= 270.0);
    }

    #[test]
    fn the_message_sits_above_the_lantern() {
        assert_eq!(osd_top(720.0, false, 0), theme::OSD_TOP);
        assert_eq!(osd_top(720.0, true, 0), layer::OSD_TOP_UNDER_HEADER);
        assert_eq!(osd_top(270.0, true, 0), 6.0);
    }

    #[test]
    fn the_message_sits_above_the_title_when_rows_take_the_lantern_place() {
        // Five rows are 470 dip tall: in 800 dip the block starts at 165.
        assert_eq!(osd_top(800.0, false, 5), theme::OSD_TOP);
        assert_eq!(osd_top(330.0, true, 3), 6.0);
    }

    #[test]
    fn rows_fit_the_window_and_the_plain_screen_returns_when_none_do() {
        // 330 dip leaves room for three rows (the Windows window of the same size shows three).
        assert_eq!(visible_rows((683.0, 330.0), 5), 3);
        assert_eq!(visible_rows((683.0, 330.0), 2), 2);
        assert_eq!(visible_rows((683.0, 120.0), 5), 0);
        assert_eq!(visible_rows((683.0, 800.0), 5), 5);
        assert!(recent_layout(683.0, 120.0, 0).is_none());
    }

    #[test]
    fn the_rows_block_is_centred_in_order_and_inside_the_window() {
        let (w, h) = (683.0, 330.0);
        let rows = visible_rows((w, h), 5);
        let l = recent_layout(w, h, rows).expect("rows");
        assert_eq!(l.rows.len(), 3);
        assert_eq!(l.block.x, ((w - l.block.w) / 2.0).round());
        assert!(l.block.bottom() <= h - 16.0 + 1.0);
        // Visual order is Tab order: the button, then the rows from top to bottom, none overlapping.
        assert!(l.name.bottom() <= l.button.y);
        assert!(l.button.bottom() <= l.heading.y);
        assert!(l.heading.bottom() <= l.rows[0].y);
        for pair in l.rows.windows(2) {
            assert!(pair[0].bottom() <= pair[1].y);
        }
        assert!(
            l.rows
                .last()
                .is_some_and(|r| r.bottom() <= l.block.bottom())
        );
        assert!(
            l.rows
                .iter()
                .all(|r| r.x >= l.block.x && r.right() <= l.block.right())
        );
        // A narrow window shrinks the block instead of cutting the rows.
        let narrow = recent_layout(300.0, 330.0, 2).expect("rows");
        assert_eq!(narrow.block.w, 280.0);
        assert!(narrow.button.right() <= narrow.block.right());
    }

    /// Draws the start screen with five rows of Continue watching, and the settings panel with its
    /// group titles, into PNG files (1280x720), to look at them: needs a display, so it only runs
    /// on request (`cargo test render_png -- --ignored`, in the GNOME session). The files go to
    /// `LANTERNA_PANEL_PNG` (a folder, default `/tmp`).
    #[test]
    #[ignore = "needs a display; writes PNG files"]
    fn render_png() {
        use crate::ui::paint::{Cache, Painter};
        use crate::ui::settings::{SettingsPanel, rows_for};
        use gtk::prelude::*;
        use std::cell::RefCell;

        gtk::init().expect("a display");
        strings::set_language(strings::Lang::En);
        let dir = std::env::var("LANTERNA_PANEL_PNG").unwrap_or_else(|_| "/tmp".into());
        let render = |node: gtk::gsk::RenderNode, name: &str| {
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).unwrap();
            renderer
                .render_texture(&node, None)
                .save_to_png(format!("{dir}/{name}-1280x720.png"))
                .unwrap();
            renderer.unrealize();
        };

        // The start screen, inside a real window so that it is laid out.
        let window = gtk::Window::new();
        window.set_default_size(1280, 720);
        let empty = Empty::new();
        window.set_child(Some(&empty));
        let names = [
            ("holiday-in-rome.mkv", 0.42),
            ("lecture 03 - graphs.mp4", 0.08),
            ("concert.webm", 0.77),
            (
                "a-very-long-name-that-has-to-be-cut-somewhere-because-it-does-not-fit.mkv",
                0.5,
            ),
            ("trailer.mov", 0.95),
        ];
        empty.set_recent(
            names
                .iter()
                .enumerate()
                .map(|(i, (name, at))| RecentEntry {
                    path: PathBuf::from(format!("/media/{name}")),
                    position: at * 3600.0,
                    duration: 3600.0,
                    opened_at: 100 - i as u64,
                })
                .collect(),
        );
        // Stand-in thumbnails: a gradient per row, 16:9.
        let images = names
            .iter()
            .enumerate()
            .map(|(i, (name, at))| {
                let (w, h) = (160usize, 90usize);
                let mut bytes = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    for x in 0..w {
                        bytes.extend([
                            (40 + x as u32 * 80 / w as u32 + i as u32 * 20) as u8,
                            (60 + y as u32 * 90 / h as u32) as u8,
                            (110 + i as u32 * 25) as u8,
                            255,
                        ]);
                    }
                }
                let texture = gtk::gdk::MemoryTexture::new(
                    w as i32,
                    h as i32,
                    gtk::gdk::MemoryFormat::R8g8b8a8,
                    &glib::Bytes::from_owned(bytes),
                    w * 4,
                );
                (
                    PathBuf::from(format!("/media/{name}")),
                    at * 3600.0,
                    texture.upcast::<gdk::Texture>(),
                )
            })
            .collect();
        empty.set_recent_images(images);
        window.present();
        let context = glib::MainContext::default();
        for _ in 0..200 {
            while context.iteration(false) {}
            if empty.width() == 1280 && empty.height() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let snap = gtk::Snapshot::new();
        snap.append_color(
            &gtk::gdk::RGBA::new(0.08, 0.09, 0.11, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, 1280.0, 720.0),
        );
        gtk::WidgetPaintable::new(Some(&empty)).snapshot(
            snap.upcast_ref::<gdk::Snapshot>(),
            empty.width() as f64,
            empty.height() as f64,
        );
        render(snap.to_node().expect("something was drawn"), "empty-recent");

        // The settings panel over a stand-in for a video.
        let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
        let at = crate::ui::layout::panel_rect(1280.0, 720.0, 47.0, theme::SETTINGS_W);
        let panel = SettingsPanel::new(rows_for(&lanterna_core::Settings::default()), at.h);
        let snap = gtk::Snapshot::new();
        snap.append_color(
            &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, 1280.0, 720.0),
        );
        let cache = RefCell::new(Cache::new());
        let p = Painter::new(&snap, &widget, &cache);
        p.glass(at, theme::SETTINGS_RADIUS, theme::SETTINGS_BG);
        p.translate(at.x, at.y);
        crate::ui::panel::draw_settings(&p, &panel);
        render(
            snap.to_node().expect("something was drawn"),
            "settings-groups",
        );
    }
}
