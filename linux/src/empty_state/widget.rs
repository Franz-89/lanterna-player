//! The empty state: the amber lantern, the app name, a hint and the "open file" button, shown
//! while no video is open (the same picture and proportions as windows/src/empty_state/empty.rs). With
//! files to continue, a small lantern stays above "Continue watching": up to five rows with a
//! thumbnail, the name and the progress, as many as fit under it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use lanterna_core::RecentEntry;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use crate::controls::layer;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::draw::paint::{Align, Cache, Font, Painter};
use crate::empty_state::recent;
use crate::empty_state::recent::{progress, recent_name};
use crate::i18n;
use crate::theme::{self, Color};

mod helpers;
mod layout;

use helpers::*;
pub(crate) use layout::*;

// Vertical layout, in dip, of the start screen with Continue watching: the title, the Open button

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
                self.draw_lantern(&p, recent.lantern, recent.lantern_scale);
                self.draw_recent(&p, &recent, &rows);
                return;
            }
            let l = layout(w, h);
            self.draw_lantern(&p, l.lantern, l.lantern_scale);
            p.text(
                i18n::app_name(),
                l.name,
                Align::Center,
                Font::EMPTY_NAME,
                theme::TEXT,
            );
            p.text(
                i18n::empty_hint(),
                l.hint,
                Align::Center,
                Font::EMPTY_HINT,
                theme::TEXT_DIM,
            );
            self.draw_button(&p, l.button, self.focus_index() == 0);
        }
    }

    impl Empty {
        /// The part with the keyboard focus, kept on a row that is still shown.
        pub fn focus_index(&self) -> usize {
            clamp_focus(self.focus_item.get(), self.shown_rows().len())
        }

        /// The rows that fit in the window now.
        pub fn shown_rows(&self) -> Vec<RecentEntry> {
            let obj = self.obj();
            let entries = self.entries.borrow();
            let n = visible_rows((obj.width() as f32, obj.height() as f32), entries.len());
            entries[..n].to_vec()
        }

        /// The lantern picture at `at` (top left), scaled by `k` about its centre.
        fn draw_lantern(&self, p: &Painter, at: (f32, f32), k: f32) {
            let g = theme::LANTERN_SIZE;
            let snapshot = p.snap;
            snapshot.save();
            p.translate(at.0 + g / 2.0, at.1 + g / 2.0);
            snapshot.scale(k, k);
            p.translate(-g / 2.0, -g / 2.0);
            p.lantern(Rect::new(0.0, 0.0, g, g));
            snapshot.restore();
        }

        fn draw_recent(&self, p: &Painter, l: &RecentLayout, rows: &[RecentEntry]) {
            p.text(
                i18n::app_name(),
                l.name,
                Align::Center,
                Font::EMPTY_NAME,
                theme::TEXT,
            );
            p.text(
                i18n::continue_watching(),
                l.heading,
                Align::Left,
                Font::BODY,
                theme::TEXT_DIM,
            );
            let keyboard = self.obj().has_visible_focus();
            let focus = self.focus_index();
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
            let label_w = p.measure(i18n::open_file(), Font::BUTTON);
            let x = r.center().0 - (label_w + 26.0) / 2.0;
            p.icon(
                Icon::Folder,
                x + 9.0,
                r.center().1,
                theme::PANEL_ICON_SIZE,
                theme::INK,
            );
            p.text(
                i18n::open_file(),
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
        empty.update_property(&[gtk::accessible::Property::Label(i18n::open_file())]);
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
        let item = self.imp().focus_index();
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
        match self.imp().focus_index() {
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
            // A network address has no preview picture.
            .filter(|e| lanterna_core::media::address::from_path(&e.path).is_none())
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
            (imp.focus_index() + parts - 1) % parts
        } else {
            (imp.focus_index() + 1) % parts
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
        let now = imp.focus_index();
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
        let name = match imp.focus_index() {
            0 => i18n::open_file().to_owned(),
            n => imp
                .shown_rows()
                .get(n - 1)
                .map_or_else(|| i18n::open_file().to_owned(), row_name),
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

#[cfg(test)]
pub(crate) mod tests;
