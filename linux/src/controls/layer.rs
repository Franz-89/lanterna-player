//! The widget that draws everything laid over the video: the soft shade under the header bar, the
//! bottom bar, the centre play/pause glyph and the OSD pill. It takes no input (the controls
//! coordinator hit-tests the pointer events of the window against the model) and only redraws when
//! the model changes, so playback costs it nothing.
//!
//! It is also the parent, in the accessibility tree, of the objects that describe the drawn
//! controls to a screen reader (`a11y.rs`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::controls::{TooltipContent, VolumeTrack, Working};

use super::layout::{self, BarMode, BarSpace, Rect, WidgetId};
use super::model::{Bar, Kind, Slider, Widget};
use super::notice::{self, Severity};
use crate::a11y;
use crate::draw::icons::Icon;
use crate::draw::paint::{Align, Cache, Font, Painter};
use crate::panels::panel::Panel;
use crate::theme::{self, Color};
use crate::view360::orient_sphere;
use crate::view360::orient_sphere::OrientView;

mod draw;
mod model;

use draw::*;
pub(crate) use model::*;

/// Top of the OSD pill under the header bar.
pub const OSD_TOP_UNDER_HEADER: f32 = 54.0;

/// Top of the OSD pill in picture-in-picture.
const OSD_TOP_PIP: f32 = 8.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Layer {
        pub model: RefCell<Model>,
        /// Textures of the glass panels and icons.
        pub cache: RefCell<Cache>,
        /// Told when the layer is given a new size.
        pub on_resize: RefCell<Option<std::rc::Rc<dyn Fn()>>>,
        /// The accessible objects of the controls, once something asked for them.
        pub a11y: RefCell<Option<a11y::Tree>>,
        /// The first of them, for `first_accessible_child` (which GTK may call while the tree is
        /// being updated, so it is kept apart).
        pub a11y_first: RefCell<Option<gtk::Accessible>>,
        pub a11y_started: Cell<bool>,
        /// An update of the accessible objects is queued.
        pub a11y_queued: Cell<bool>,
        /// The window's activation is followed (the focus is only exposed while it is active).
        pub a11y_window: Cell<bool>,
        /// A screen reader set the value of a slider.
        pub on_value: RefCell<Option<a11y::ValueFn>>,
        /// A screen reader (or the `activate` action) pressed the focused control.
        pub on_activate: RefCell<Option<std::rc::Rc<dyn Fn()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Layer {
        const NAME: &'static str = "LanternaControlsLayer";
        type Type = super::Layer;
        type ParentType = gtk::Widget;
        // Re-implemented over the widget's own, for the children that are not widgets.
        type Interfaces = (gtk::Accessible,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_activate_signal_from_name("activate");
        }
    }

    impl ObjectImpl for Layer {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                // The widget's activate action: GTK lists it to assistive technology, and
                // running it presses the control that has the keyboard focus.
                vec![
                    glib::subclass::Signal::builder("activate")
                        .action()
                        .class_handler(|args| {
                            let layer = args[0].get::<super::Layer>().expect("the layer");
                            let f = layer.imp().on_activate.borrow().clone();
                            if let Some(f) = f {
                                f();
                            }
                            None
                        })
                        .build(),
                ]
            })
        }
    }

    impl AccessibleImpl for Layer {
        fn first_accessible_child(&self) -> Option<gtk::Accessible> {
            // Assistive technology is looking: from now on the controls are described.
            self.obj().start_a11y();
            self.a11y_first.borrow().clone()
        }
    }

    impl WidgetImpl for Layer {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.model
                .borrow_mut()
                .sync_geometry(width as f32, height as f32);
            let on_resize = self.on_resize.borrow().clone();
            if let Some(f) = on_resize {
                f();
            }
            self.obj().queue_a11y();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let model = self.model.borrow();
            let widget: &gtk::Widget = obj.upcast_ref();
            draw(&Painter::new(snapshot, widget, &self.cache), &model, w, h);
        }
    }
}

glib::wrapper! {
    pub struct Layer(ObjectSubclass<imp::Layer>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Layer {
    pub fn new() -> Layer {
        let layer: Layer = glib::Object::new();
        layer.set_can_target(false);
        layer.set_can_focus(false);
        layer.set_focusable(false);
        layer
    }

    /// Reads or changes the model; the caller asks for the redraw.
    pub fn with<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        let r = f(&mut self.imp().model.borrow_mut());
        self.queue_a11y();
        r
    }

    /// `f` runs when a screen reader sets the value of the seek or volume slider; it returns
    /// whether the value was taken.
    pub fn connect_a11y_value(&self, f: impl Fn(a11y::Key, f64) -> bool + 'static) {
        *self.imp().on_value.borrow_mut() = Some(Rc::new(f));
    }

    /// `f` runs when assistive technology activates the layer: it presses the control that has
    /// the keyboard focus, as Space or Enter would.
    pub fn connect_a11y_activate(&self, f: impl Fn() + 'static) {
        *self.imp().on_activate.borrow_mut() = Some(Rc::new(f));
    }

    /// Starts describing the controls to assistive technology (once). Called when a screen reader
    /// asks for the layer's children and when the keyboard moves the focus ring, which is how a
    /// screen reader user goes through the controls; before that nothing is built.
    pub fn start_a11y(&self) {
        let imp = self.imp();
        if imp.a11y_started.replace(true) {
            return;
        }
        let weak = self.downgrade();
        let on_value: a11y::ValueFn = Rc::new(move |id, v| {
            let f = weak
                .upgrade()
                .and_then(|l| l.imp().on_value.borrow().clone());
            f.is_some_and(|f| f(id, v))
        });
        *imp.a11y.borrow_mut() = Some(a11y::Tree::new(on_value));
        self.sync_a11y();
    }

    /// Queues an update of the accessible objects (coalesced to one per main loop turn).
    fn queue_a11y(&self) {
        let imp = self.imp();
        if !imp.a11y_started.get() || imp.a11y_queued.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(layer) = weak.upgrade() {
                layer.sync_a11y();
            }
        });
    }

    fn sync_a11y(&self) {
        let imp = self.imp();
        imp.a11y_queued.set(false);
        let mut specs = {
            let model = imp.model.borrow();
            a11y::describe(&model, self.width() as f32, self.height() as f32)
        };
        // Like real widgets, a control has the focus only while its window is the active one.
        let window = self.root().and_downcast::<gtk::Window>();
        if let Some(window) = window.as_ref()
            && !imp.a11y_window.replace(true)
        {
            let weak = self.downgrade();
            window.connect_is_active_notify(move |_| {
                if let Some(layer) = weak.upgrade() {
                    layer.queue_a11y();
                }
            });
        }
        let active = window.is_some_and(|w| w.is_active());
        if !active {
            for s in &mut specs {
                s.focused = false;
            }
        }
        let Ok(mut tree) = imp.a11y.try_borrow_mut() else {
            // Re-entered from GTK while updating: the queued update catches up.
            self.queue_a11y();
            return;
        };
        if let Some(tree) = tree.as_mut() {
            tree.sync(&specs, self.upcast_ref(), &imp.a11y_first, active);
        }
    }

    /// `f` runs whenever the layer gets a new size (not while the model is borrowed).
    pub fn connect_resized(&self, f: impl Fn() + 'static) {
        *self.imp().on_resize.borrow_mut() = Some(std::rc::Rc::new(f));
    }

    pub fn read<R>(&self, f: impl FnOnce(&Model) -> R) -> R {
        f(&self.imp().model.borrow())
    }
}

#[cfg(test)]
pub(crate) mod tests;
