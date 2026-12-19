//! The GTK accessible objects that stand for the drawn controls.

use super::*;

// ---------------------------------------------------------------------------- the GTK objects

/// Told when a screen reader sets a slider's value; returns whether the value was taken.
pub type ValueFn = Rc<dyn Fn(WidgetId, f64) -> bool>;
pub(super) type SetFn = Rc<dyn Fn(f64) -> bool>;

/// What every exposed object keeps: GTK asks for it through the `GtkAccessible` vfuncs, which may
/// run while the tree is being updated, so it lives in cells of the object and not in the tree.
pub struct Core {
    role: Cell<gtk::AccessibleRole>,
    ctx: RefCell<Option<gtk::ATContext>>,
    pub(crate) bounds: Cell<(i32, i32, i32, i32)>,
    pub(crate) focusable: Cell<bool>,
    pub(crate) focused: Cell<bool>,
    pub(crate) first_child: glib::WeakRef<gtk::Accessible>,
    pub(crate) next: glib::WeakRef<gtk::Accessible>,
    /// Sliders: a screen reader set a value.
    pub(crate) on_set: RefCell<Option<SetFn>>,
}

impl Default for Core {
    fn default() -> Core {
        Core {
            role: Cell::new(gtk::AccessibleRole::Generic),
            ctx: RefCell::new(None),
            bounds: Cell::new((0, 0, 0, 0)),
            focusable: Cell::new(false),
            focused: Cell::new(false),
            first_child: glib::WeakRef::new(),
            next: glib::WeakRef::new(),
            on_set: RefCell::new(None),
        }
    }
}

impl Core {
    fn properties() -> Vec<glib::ParamSpec> {
        vec![glib::ParamSpecOverride::for_interface::<gtk::Accessible>(
            "accessible-role",
        )]
    }

    fn set_property(&self, value: &glib::Value, pspec: &glib::ParamSpec) {
        if pspec.name() == "accessible-role"
            && let Ok(role) = value.get::<gtk::AccessibleRole>()
        {
            self.role.set(role);
        }
    }

    fn property(&self, _pspec: &glib::ParamSpec) -> glib::Value {
        self.role.get().to_value()
    }

    fn at_context(&self, obj: &gtk::Accessible) -> Option<gtk::ATContext> {
        if let Some(ctx) = self.ctx.borrow().as_ref() {
            return Some(ctx.clone());
        }
        let ctx = gtk::ATContext::create(self.role.get(), obj, &gdk::Display::default()?)?;
        *self.ctx.borrow_mut() = Some(ctx.clone());
        Some(ctx)
    }

    fn platform_state(&self, state: gtk::AccessiblePlatformState) -> bool {
        match state {
            gtk::AccessiblePlatformState::Focusable => self.focusable.get(),
            gtk::AccessiblePlatformState::Focused => self.focused.get(),
            _ => false,
        }
    }
}

/// Declares an accessible object type around `Core` implementing the interfaces `$iface`.
macro_rules! node_type {
    ($module:ident, $ty:ident, $gname:literal, ($($iface:ty),*)) => {
        mod $module {
            use super::*;

            #[derive(Default)]
            pub struct $ty {
                pub core: Core,
            }

            #[glib::object_subclass]
            impl ObjectSubclass for $ty {
                const NAME: &'static str = $gname;
                type Type = super::$ty;
                type ParentType = glib::Object;
                type Interfaces = ($($iface,)*);
            }

            impl ObjectImpl for $ty {
                fn properties() -> &'static [glib::ParamSpec] {
                    static PROPS: std::sync::OnceLock<Vec<glib::ParamSpec>> = std::sync::OnceLock::new();
                    PROPS.get_or_init(Core::properties)
                }

                fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
                    self.core.set_property(value, pspec);
                }

                fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
                    self.core.property(pspec)
                }
            }

            impl AccessibleImpl for $ty {
                fn platform_state(&self, state: gtk::AccessiblePlatformState) -> bool {
                    self.core.platform_state(state)
                }

                fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
                    Some(self.core.bounds.get())
                }

                fn at_context(&self) -> Option<gtk::ATContext> {
                    self.core.at_context(self.obj().upcast_ref())
                }

                fn accessible_parent(&self) -> Option<gtk::Accessible> {
                    // Set on the context with `gtk_accessible_set_accessible_parent`.
                    None
                }

                fn first_accessible_child(&self) -> Option<gtk::Accessible> {
                    self.core.first_child.upgrade()
                }

                fn next_accessible_sibling(&self) -> Option<gtk::Accessible> {
                    self.core.next.upgrade()
                }
            }
        }

        glib::wrapper! {
            pub struct $ty(ObjectSubclass<$module::$ty>) @implements $($iface),*;
        }
    };
}

node_type!(node_imp, Node, "LanternaA11yNode", (gtk::Accessible));
node_type!(
    range_imp,
    RangeNode,
    "LanternaA11yRange",
    (gtk::Accessible, gtk::AccessibleRange)
);

impl AccessibleRangeImpl for range_imp::RangeNode {
    fn set_current_value(&self, value: f64) -> bool {
        let on_set = self.core.on_set.borrow().clone();
        on_set.is_some_and(|f| f(value))
    }
}

pub(super) fn core_of(obj: &gtk::Accessible) -> &Core {
    if let Some(n) = obj.downcast_ref::<Node>() {
        &n.imp().core
    } else {
        &obj.downcast_ref::<RangeNode>()
            .expect("an a11y node")
            .imp()
            .core
    }
}
