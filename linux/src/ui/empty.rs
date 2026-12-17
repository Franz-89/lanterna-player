//! The empty state: the amber lantern, the app name, a hint and the "open file" button, shown
//! while no video is open (the same picture and proportions as windows/src/ui/empty.rs).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::layer;
use super::layout::Rect;
use super::model::Icon;
use super::paint::{Align, Cache, Font, Painter};
use crate::strings;
use crate::theme::{self, Color};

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

/// Top of the message pill while the empty state shows: above the lantern, even in a short window.
pub fn osd_top(h: f32, header_visible: bool) -> f32 {
    let normal = if header_visible {
        layer::OSD_TOP_UNDER_HEADER
    } else {
        theme::OSD_TOP
    };
    normal
        .min((h - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP - theme::OSD_PILL_H - 8.0)
        .max(6.0)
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
            let r = self.obj().button_rect();
            Some((
                x + r.x.round() as i32,
                y + r.y.round() as i32,
                r.w.round() as i32,
                r.h.round() as i32,
            ))
        }
    }

    impl WidgetImpl for Empty {
        /// Only the button takes the pointer; elsewhere the window behaves as without the layer.
        fn contains(&self, x: f64, y: f64) -> bool {
            self.obj().button_rect().contains(x as f32, y as f32)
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
            self.draw_button(&p, l.button);
        }
    }

    impl Empty {
        fn draw_button(&self, p: &Painter, r: Rect) {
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
            if self.obj().has_visible_focus() {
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
        self.update_property(&[gtk::accessible::Property::Label(strings::open_file())]);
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

    fn button_rect(&self) -> Rect {
        layout(self.width() as f32, self.height() as f32).button
    }

    fn activate_open(&self) {
        let open = self.imp().on_open.borrow().clone();
        if let Some(open) = open {
            open();
        }
    }

    fn connect_controllers(&self) {
        let weak = self.downgrade();
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter({
            let weak = weak.clone();
            move |_, _, _| set_goal(&weak, 1.0)
        });
        motion.connect_leave({
            let weak = weak.clone();
            move |_| set_goal(&weak, 0.0)
        });
        self.add_controller(motion);

        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_PRIMARY);
        click.connect_pressed({
            let weak = weak.clone();
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(this) = weak.upgrade() {
                    this.imp().pressed.set(true);
                    this.queue_draw();
                }
            }
        });
        click.connect_released({
            let weak = weak.clone();
            move |_, _, x, y| {
                if let Some(this) = weak.upgrade() {
                    this.imp().pressed.set(false);
                    this.queue_draw();
                    if this.button_rect().contains(x as f32, y as f32) {
                        this.activate_open();
                    }
                }
            }
        });
        click.connect_stopped({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.imp().pressed.set(false);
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
                if plain && matches!(key, Key::Return | Key::KP_Enter | Key::space) {
                    if let Some(this) = weak.upgrade() {
                        this.activate_open();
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
        assert_eq!(osd_top(720.0, false), theme::OSD_TOP);
        assert_eq!(osd_top(720.0, true), layer::OSD_TOP_UNDER_HEADER);
        assert_eq!(osd_top(270.0, true), 6.0);
    }
}
