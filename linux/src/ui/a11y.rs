//! Accessibility of the drawn controls: what the bar, the orientation sphere and the side panels look like to
//! a screen reader (AT-SPI, through GTK). The names, roles and values are the ones the Windows app
//! gives UI Automation (`windows/src/app/uia_bridge.rs`).
//!
//! The controls are painted by the layer, so GTK knows nothing about them. Each one is exposed as a
//! small object implementing `GtkAccessible` (GTK >= 4.10 allows non-widget accessibles), a child
//! of the layer in the accessibility tree. `describe` turns the layer's model into a flat list of
//! `Spec`s (pure, tested); `Tree` keeps one object per spec and pushes only what changed.
//!
//! Nothing is built until assistive technology asks for the layer's children or the keyboard moves
//! the focus ring (see `Layer::start_a11y`), so a session without a screen reader pays nothing.
//!
//! GTK only offers AT-SPI actions ("click") to widgets, not to these objects: a screen reader user
//! activates the focused control with Space or Enter, as on the keyboard. Values can be set: the
//! seek and volume sliders implement `GtkAccessibleRange`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::about::AboutPanel;
use super::about::Part as AboutPart;
use super::layer::Model;
use super::layout::{self, Rect, WidgetId};
use super::model::{Kind, Widget};
use super::orient_sphere;
use super::panel::Panel;
use super::playlist::{Part as PlaylistPart, PlaylistPanel};
use super::settings::{Control, Part as SettingsPart, SettingsPanel, Stop};
use super::shortcuts::ShortcutsPanel;
use crate::strings;
use crate::util::fmt_time;

// ---------------------------------------------------------------------------- what is exposed

/// Identifies an exposed control (mirrors `ElemId` of the Windows app).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Bar(WidgetId),
    /// The title of the audio file.
    AudioTitle,
    /// Its "Artist · Album" line.
    AudioDetails,
    Orient,
    Settings,
    SettingsClose,
    /// Row `.0` of the settings panel.
    Row(usize),
    /// Choice `.1` of the segmented row `.0`.
    Segment(usize, usize),
    About,
    AboutClose,
    AboutVersion,
    AboutLicences,
    AboutNotices,
    AboutItem(usize),
    Shortcuts,
    ShortcutsClose,
    /// Line `.0` of the shortcuts panel (a heading or a shortcut).
    ShortcutsLine(usize),
    Playlist,
    PlaylistClose,
    PlaylistList,
    /// Row `.0` of the playlist.
    PlaylistItem(usize),
}

/// The roles in use, with their UI Automation counterpart on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Button (Invoke).
    Button,
    /// Slider (RangeValue).
    Slider,
    /// Text.
    Label,
    /// CheckBox (Toggle).
    CheckBox,
    /// RadioButton (SelectionItem).
    Radio,
    /// Group and Pane.
    Group,
    /// List.
    List,
    /// ListItem (SelectionItem).
    ListItem,
}

impl Role {
    fn gtk(self) -> gtk::AccessibleRole {
        match self {
            Role::Button => gtk::AccessibleRole::Button,
            Role::Slider => gtk::AccessibleRole::Slider,
            Role::Label => gtk::AccessibleRole::Label,
            Role::CheckBox => gtk::AccessibleRole::Checkbox,
            Role::Radio => gtk::AccessibleRole::Radio,
            Role::Group => gtk::AccessibleRole::Group,
            Role::List => gtk::AccessibleRole::List,
            Role::ListItem => gtk::AccessibleRole::ListItem,
        }
    }
}

/// Value of a slider (or of the orientation sphere); `text` is what a screen reader says instead of the bare
/// number, when the number alone would not do.
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub now: f64,
    pub text: Option<String>,
}

/// One exposed control.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub key: Key,
    /// `None`: a child of the layer.
    pub parent: Option<Key>,
    pub role: Role,
    pub name: String,
    pub description: Option<String>,
    pub range: Option<Range>,
    /// Check boxes and radio buttons.
    pub checked: Option<bool>,
    /// List items: the one that is selected (the file that plays).
    pub selected: Option<bool>,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    /// The value moves by itself (the seek bar while the video plays).
    pub ticking: bool,
    /// Relative to the parent, in layer pixels (dip).
    pub bounds: Rect,
}

impl Spec {
    fn new(
        key: Key,
        parent: Option<Key>,
        role: Role,
        name: impl Into<String>,
        bounds: Rect,
    ) -> Spec {
        Spec {
            key,
            parent,
            role,
            name: name.into(),
            description: None,
            range: None,
            checked: None,
            selected: None,
            enabled: true,
            focusable: false,
            focused: false,
            ticking: false,
            bounds,
        }
    }
}

/// What the layer shows, as a screen reader should see it, in tree order (a parent before its
/// children). `w` and `h` are the size of the layer.
pub fn describe(m: &Model, w: f32, h: f32) -> Vec<Spec> {
    let mut out = Vec::new();
    let panel = m.panel.as_ref().filter(|_| m.panel_open);
    if m.wanted {
        // Without a file the bar does not exist; the empty state is a widget of its own.
        let bar = m.bar_rect(w, h);
        if let Some(audio) = &m.audio {
            let g = audio.geometry(w, h);
            let (x, y) = audio.origin(&g);
            let at = |r: Rect| Rect::new(x + r.x, y + r.y, r.w, r.h);
            if !audio.title.is_empty() {
                out.push(Spec::new(
                    Key::AudioTitle,
                    None,
                    Role::Label,
                    audio.title.clone(),
                    at(g.title),
                ));
            }
            if let Some(r) = g.details {
                out.push(Spec::new(
                    Key::AudioDetails,
                    None,
                    Role::Label,
                    audio.details.clone(),
                    at(r),
                ));
            }
        }
        for widget in m.bar.widgets.iter().filter(|w| w.visible) {
            out.push(bar_spec(m, widget, bar, panel.is_some()));
        }
        if let Some(view) = m.orient {
            let r = orient_sphere::rect(layout::content_width(w, m.reserve_t()), m.panel_top);
            let heading = crate::look360::heading_degrees(f64::from(view.yaw));
            let fov = crate::look360::fov_degrees(f64::from(view.fov));
            let mut s = Spec::new(Key::Orient, None, Role::Button, strings::reset_view(), r);
            // Windows: the heading is the value, heading and field of view the help text.
            s.range = Some(Range {
                min: 0.0,
                max: 359.0,
                now: f64::from(heading),
                text: Some(strings::heading(heading)),
            });
            s.description = Some(strings::compass_help(heading, fov));
            out.push(s);
        }
    }
    let at = layout::panel_rect(w, h, m.panel_top, m.panel_width(w));
    match panel {
        Some(Panel::Settings(s)) => settings_specs(s, at, &mut out),
        Some(Panel::About(a)) => about_specs(a, at, &mut out),
        Some(Panel::Shortcuts(s)) => shortcuts_specs(s, at, &mut out),
        Some(Panel::Playlist(l)) => playlist_specs(l, at, &mut out),
        None => {}
    }
    out
}

fn bar_name(m: &Model, w: &Widget) -> String {
    let v = &m.bar.view;
    match w.id {
        WidgetId::PlayPause => if v.paused {
            strings::acc_play()
        } else {
            strings::acc_pause()
        }
        .to_string(),
        WidgetId::Previous => strings::acc_previous().to_string(),
        WidgetId::Next => strings::acc_next().to_string(),
        WidgetId::Elapsed | WidgetId::Total => {
            let text = match &w.kind {
                Kind::Label { text, .. } => text.as_str(),
                _ => "",
            };
            let what = if w.id == WidgetId::Elapsed {
                strings::acc_elapsed()
            } else {
                strings::acc_total()
            };
            strings::accessibility_time(what, text)
        }
        WidgetId::Seek => strings::acc_seek().to_string(),
        WidgetId::Mute => if v.muted {
            strings::acc_unmute()
        } else {
            strings::acc_mute()
        }
        .to_string(),
        WidgetId::Volume => strings::acc_volume().to_string(),
        WidgetId::Subtitles => strings::acc_subtitles().to_string(),
        WidgetId::Cast => strings::acc_cast().to_string(),
        WidgetId::Fullscreen => if v.fullscreen {
            strings::acc_windowed()
        } else {
            strings::acc_fullscreen()
        }
        .to_string(),
        WidgetId::Restore => strings::pip_restore().to_string(),
        WidgetId::Close => strings::pip_close().to_string(),
    }
}

fn bar_spec(m: &Model, w: &Widget, bar: Rect, panel_open: bool) -> Spec {
    let role = match &w.kind {
        Kind::Slider(_) => Role::Slider,
        Kind::Label { .. } if !w.clickable => Role::Label,
        _ => Role::Button,
    };
    let at = Rect::new(bar.x + w.rect.x, bar.y + w.rect.y, w.rect.w, w.rect.h);
    let mut s = Spec::new(Key::Bar(w.id), None, role, bar_name(m, w), at);
    s.enabled = w.enabled;
    s.focusable = w.is_interactive();
    // The open panel has the keyboard; the ring of the bar is gone then.
    s.focused = w.focused && !panel_open;
    let v = &m.bar.view;
    s.range = match w.id {
        WidgetId::Seek => {
            s.ticking = v.has_media && !v.paused;
            let max = v.duration.max(0.0);
            // Whole seconds, like the text: the value then changes once a second while the
            // video plays, not on every frame.
            let now = v.position.clamp(0.0, max).floor();
            Some(Range {
                min: 0.0,
                max,
                now,
                text: Some(strings::seek_value(&fmt_time(now), &fmt_time(max))),
            })
        }
        WidgetId::Volume => {
            let now = if v.muted {
                0.0
            } else {
                v.volume.clamp(0.0, 100.0)
            };
            // No text: Orca already says the number as a percentage.
            Some(Range {
                min: 0.0,
                max: 100.0,
                now,
                text: None,
            })
        }
        _ => None,
    };
    s
}

fn settings_specs(p: &SettingsPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::Settings,
        None,
        Role::Group,
        strings::settings_title(),
        at,
    ));
    let parent = Some(Key::Settings);
    let mut close = Spec::new(
        Key::SettingsClose,
        parent,
        Role::Button,
        strings::settings_close(),
        SettingsPanel::close_rect(),
    );
    close.focusable = true;
    close.focused = p.focus == Stop::Close;
    out.push(close);
    let parts = p.parts();
    for (i, row) in p.rows.iter().enumerate() {
        let control = p.control_rect(i);
        let focused = p.focus == Stop::Row(i);
        let mut s = Spec::new(Key::Row(i), parent, Role::Group, row.label, control);
        s.focusable = true;
        match &row.control {
            Control::Switch { on } => {
                s.role = Role::CheckBox;
                s.checked = Some(*on);
                s.description = row.hint.map(str::to_string);
                s.focused = focused;
            }
            Control::Stepper { .. } => {
                // Windows: a button that moves to the next choice, the choice as its value.
                s.role = Role::Button;
                s.description = Some(row.selected_label());
                s.focused = focused;
            }
            Control::Action { value, .. } => {
                // A button: its text is the label of the row, the value follows as its description.
                s.role = Role::Button;
                s.description = Some(value.clone());
                s.focused = focused;
            }
            Control::Segmented { .. } => {}
        }
        out.push(s);
        if let Control::Segmented { options, selected } = &row.control {
            for (j, option) in options.iter().enumerate() {
                let r = parts
                    .iter()
                    .find(|(part, _)| *part == SettingsPart::Segment(i, j))
                    .map_or(control, |(_, r)| *r);
                let mut c = Spec::new(
                    Key::Segment(i, j),
                    Some(Key::Row(i)),
                    Role::Radio,
                    option.clone(),
                    Rect::new(r.x - control.x, r.y - control.y, r.w, r.h),
                );
                c.checked = Some(*selected == j);
                c.focusable = true;
                // The keyboard is on the row; the choice it changes is the one that has the focus.
                c.focused = focused && *selected == j;
                out.push(c);
            }
        }
    }
}

fn about_specs(a: &AboutPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::About,
        None,
        Role::Group,
        strings::menu_about(),
        at,
    ));
    let parent = Some(Key::About);
    let button = |key: Key, part: AboutPart, name: &str| {
        a.part_rect(part).map(|r| {
            let mut s = Spec::new(key, parent, Role::Button, name, r);
            s.focusable = true;
            s.focused = a.focus == part;
            s
        })
    };
    out.extend(button(
        Key::AboutClose,
        AboutPart::Close,
        strings::about_close(),
    ));
    out.push(Spec::new(
        Key::AboutVersion,
        parent,
        Role::Label,
        format!("{} {}", strings::about_version(), a.version),
        a.version_rect(),
    ));
    if a.has_licences {
        out.extend(button(
            Key::AboutLicences,
            AboutPart::Licences,
            strings::about_open_licenses(),
        ));
    }
    if a.has_notices {
        out.extend(button(
            Key::AboutNotices,
            AboutPart::Notices,
            strings::about_open_notices(),
        ));
    }
    for (n, text) in a.item_texts().into_iter().enumerate() {
        out.push(Spec::new(
            Key::AboutItem(n),
            parent,
            Role::Label,
            text,
            a.item_rect(n),
        ));
    }
}

fn shortcuts_specs(s: &ShortcutsPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::Shortcuts,
        None,
        Role::Group,
        strings::shortcuts_title(),
        at,
    ));
    let parent = Some(Key::Shortcuts);
    let mut close = Spec::new(
        Key::ShortcutsClose,
        parent,
        Role::Button,
        strings::shortcuts_close(),
        s.close_rect(),
    );
    close.focusable = true;
    close.focused = s.focus_visible;
    out.push(close);
    for (n, item) in s.items().into_iter().enumerate() {
        out.push(Spec::new(
            Key::ShortcutsLine(n),
            parent,
            Role::Label,
            item.name,
            item.rect,
        ));
    }
}

fn playlist_specs(l: &PlaylistPanel, at: Rect, out: &mut Vec<Spec>) {
    let title = strings::text(strings::Key::PlaylistTitle);
    out.push(Spec::new(Key::Playlist, None, Role::Group, title, at));
    let parent = Some(Key::Playlist);
    let mut close = Spec::new(
        Key::PlaylistClose,
        parent,
        Role::Button,
        strings::text(strings::Key::PlaylistClose),
        l.close_rect(),
    );
    close.focusable = true;
    close.focused = l.focus_visible && l.focus == PlaylistPart::Close;
    out.push(close);
    out.push(Spec::new(
        Key::PlaylistList,
        parent,
        Role::List,
        title,
        l.list_rect(),
    ));
    let list = l.list_rect();
    for (index, name) in l.names().iter().enumerate() {
        // Relative to the list. A row scrolled out of it has no place on screen: it keeps an empty one.
        let bounds = l.visible_row_rect(index).map_or_else(Rect::default, |r| {
            Rect::new(r.x - list.x, r.y - list.y, r.w, r.h)
        });
        let mut item = Spec::new(
            Key::PlaylistItem(index),
            Some(Key::PlaylistList),
            Role::ListItem,
            name.as_str(),
            bounds,
        );
        item.focusable = true;
        item.focused = l.focus_visible && l.focus == PlaylistPart::File(index);
        item.selected = Some(index == l.current);
        out.push(item);
    }
}

// ---------------------------------------------------------------------------- the GTK objects

/// Told when a screen reader sets a slider's value; returns whether the value was taken.
pub type ValueFn = Rc<dyn Fn(WidgetId, f64) -> bool>;
type SetFn = Rc<dyn Fn(f64) -> bool>;

/// What every exposed object keeps: GTK asks for it through the `GtkAccessible` vfuncs, which may
/// run while the tree is being updated, so it lives in cells of the object and not in the tree.
pub struct Core {
    role: Cell<gtk::AccessibleRole>,
    ctx: RefCell<Option<gtk::ATContext>>,
    bounds: Cell<(i32, i32, i32, i32)>,
    focusable: Cell<bool>,
    focused: Cell<bool>,
    first_child: glib::WeakRef<gtk::Accessible>,
    next: glib::WeakRef<gtk::Accessible>,
    /// Sliders: a screen reader set a value.
    on_set: RefCell<Option<SetFn>>,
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

fn core_of(obj: &gtk::Accessible) -> &Core {
    if let Some(n) = obj.downcast_ref::<Node>() {
        &n.imp().core
    } else {
        &obj.downcast_ref::<RangeNode>()
            .expect("an a11y node")
            .imp()
            .core
    }
}

// ---------------------------------------------------------------------------- the tree

struct Entry {
    obj: gtk::Accessible,
    /// What was last pushed; `None` before the first push.
    last: Option<Spec>,
    /// Shown to assistive technology (not hidden).
    exposed: bool,
    /// Parent and next sibling it is linked with.
    link: Option<(Option<gtk::Accessible>, Option<gtk::Accessible>)>,
    /// Sliders: the value last given to GTK.
    pushed_now: Option<f64>,
}

/// The exposed objects, one per control ever shown (a control that goes away is hidden, which GTK
/// reports as a removed child, and comes back as the same object).
pub struct Tree {
    nodes: HashMap<(Key, Role), Entry>,
    /// The control that last took the focus. The screen reader stays on it after the focus ring
    /// goes away (the controls hiding take it off), until something else takes the focus or
    /// another window becomes active.
    locus: Option<Key>,
    /// The specs and window activation of the last update: an update that changes nothing stops
    /// there.
    last_specs: Vec<Spec>,
    last_active: bool,
    /// A screen reader set a slider's value.
    on_value: ValueFn,
}

fn round(r: Rect) -> (i32, i32, i32, i32) {
    (
        r.x.round() as i32,
        r.y.round() as i32,
        r.w.round() as i32,
        r.h.round() as i32,
    )
}

impl Tree {
    pub fn new(on_value: ValueFn) -> Tree {
        Tree {
            nodes: HashMap::new(),
            locus: None,
            last_specs: Vec::new(),
            last_active: false,
            on_value,
        }
    }

    fn create(&self, spec: &Spec) -> gtk::Accessible {
        let role = spec.role.gtk();
        let obj: gtk::Accessible = if spec.range.is_some() {
            let node: RangeNode = glib::Object::builder()
                .property("accessible-role", role)
                .build();
            if let Key::Bar(id) = spec.key {
                let f = self.on_value.clone();
                *node.imp().core.on_set.borrow_mut() = Some(Rc::new(move |v| f(id, v)));
            }
            node.upcast()
        } else {
            glib::Object::builder::<Node>()
                .property("accessible-role", role)
                .build()
                .upcast()
        };
        // Hidden until linked, so that showing it tells the screen reader a child was added.
        obj.update_state(&[gtk::accessible::State::Hidden(true)]);
        obj
    }

    /// Brings the objects in line with `specs`; `layer` is their parent and `first` its slot for
    /// the first child; `active` tells that the window is the active one.
    pub fn sync(
        &mut self,
        specs: &[Spec],
        layer: &gtk::Accessible,
        first: &RefCell<Option<gtk::Accessible>>,
        active: bool,
    ) {
        if specs == self.last_specs.as_slice() && active == self.last_active {
            return;
        }
        // Objects for new controls.
        for s in specs {
            if !self.nodes.contains_key(&(s.key, s.role)) {
                let obj = self.create(s);
                self.nodes.insert(
                    (s.key, s.role),
                    Entry {
                        obj,
                        last: None,
                        exposed: false,
                        link: None,
                        pushed_now: None,
                    },
                );
            }
        }
        let wanted: std::collections::HashSet<(Key, Role)> =
            specs.iter().map(|s| (s.key, s.role)).collect();
        let role_of: HashMap<Key, Role> = specs.iter().map(|s| (s.key, s.role)).collect();
        let obj_of =
            |nodes: &HashMap<(Key, Role), Entry>, key: Option<Key>| -> Option<gtk::Accessible> {
                let key = key?;
                nodes
                    .get(&(key, *role_of.get(&key)?))
                    .map(|e| e.obj.clone())
            };

        // Controls that went away: hidden (a removed child for the screen reader), then unlinked.
        for (_, e) in self
            .nodes
            .iter_mut()
            .filter(|(k, e)| e.exposed && !wanted.contains(*k))
        {
            let core = core_of(&e.obj);
            if core.focused.replace(false) {
                e.obj
                    .update_platform_state(gtk::AccessiblePlatformState::Focused);
            }
            e.obj.update_state(&[gtk::accessible::State::Hidden(true)]);
            core.next.set(None);
            core.first_child.set(None);
            e.exposed = false;
            e.link = None;
            e.last = None;
            e.pushed_now = None;
        }

        // Links: each control's parent and next sibling, and each parent's first child.
        let mut first_of: HashMap<Option<Key>, Key> = HashMap::new();
        for (i, s) in specs.iter().enumerate() {
            first_of.entry(s.parent).or_insert(s.key);
            let next = specs[i + 1..]
                .iter()
                .find(|n| n.parent == s.parent)
                .map(|n| n.key);
            let parent_obj = match s.parent {
                None => Some(layer.clone()),
                p => obj_of(&self.nodes, p),
            };
            let next_obj = obj_of(&self.nodes, next);
            // By object: a control whose role changed is a new object under the same key.
            let link = Some((parent_obj, next_obj));
            let e = self.nodes.get_mut(&(s.key, s.role)).expect("created above");
            if e.link != link {
                let (parent_obj, next_obj) = link.clone().expect("set above");
                let core = core_of(&e.obj);
                core.next.set(next_obj.as_ref());
                e.obj
                    .set_accessible_parent(parent_obj.as_ref(), next_obj.as_ref());
                e.link = link;
            }
        }
        let layer_first = first_of
            .get(&None)
            .and_then(|k| obj_of(&self.nodes, Some(*k)));
        *first.borrow_mut() = layer_first;
        for s in specs {
            let child = first_of
                .get(&Some(s.key))
                .and_then(|k| obj_of(&self.nodes, Some(*k)));
            let e = &self.nodes[&(s.key, s.role)];
            core_of(&e.obj).first_child.set(child.as_ref());
        }

        // Newly shown controls, then what changed. Focus is taken off before it is given, so the
        // screen reader hears only the control that gets it.
        let mut gains_focus = Vec::new();
        self.locus = match specs.iter().find(|s| s.focused) {
            Some(s) => Some(s.key),
            // The controls hid and took the ring away: Orca stays on the control and would read
            // every value change of the seek bar, so it is still held.
            None if active => self.locus,
            // Another window is active: the screen reader is there.
            None => None,
        };
        for s in specs {
            let e = self.nodes.get_mut(&(s.key, s.role)).expect("created above");
            let core = core_of(&e.obj);
            core.bounds.set(round(s.bounds));
            if core.focusable.get() != s.focusable {
                core.focusable.set(s.focusable);
                e.obj
                    .update_platform_state(gtk::AccessiblePlatformState::Focusable);
            }
            // As the focus arrives the value given last is compared: one held for long is given
            // again, so the screen reader reads the current one.
            let arriving = s.focused && !e.last.as_ref().is_some_and(|l| l.focused);
            let before = if arriving {
                e.pushed_now
            } else {
                e.last
                    .as_ref()
                    .and_then(|l| l.range.as_ref())
                    .map(|r| r.now)
            };
            let hold = holds_value(before, s, self.locus == Some(s.key));
            push(&e.obj, e.last.as_ref(), s, hold, &mut e.pushed_now);
            if !e.exposed {
                e.obj.update_state(&[gtk::accessible::State::Hidden(false)]);
                e.exposed = true;
            }
            if core.focused.get() != s.focused {
                if s.focused {
                    gains_focus.push(e.obj.clone());
                } else {
                    core.focused.set(false);
                    e.obj
                        .update_platform_state(gtk::AccessiblePlatformState::Focused);
                }
            }
            e.last = Some(s.clone());
        }
        for obj in gains_focus {
            core_of(&obj).focused.set(true);
            obj.update_platform_state(gtk::AccessiblePlatformState::Focused);
        }
        self.last_specs = specs.to_vec();
        self.last_active = active;
    }
}

/// Pushes to GTK the properties and states of `s` that differ from `last`; `hold` keeps the value
/// of a slider as it is (see `holds_value`).
fn push(
    obj: &gtk::Accessible,
    last: Option<&Spec>,
    s: &Spec,
    hold: bool,
    pushed_now: &mut Option<f64>,
) {
    use gtk::accessible::{Property, State};
    if last.is_none_or(|l| l.name != s.name) {
        obj.update_property(&[Property::Label(&s.name)]);
    }
    if last.is_none_or(|l| l.description != s.description) {
        match &s.description {
            Some(d) => obj.update_property(&[Property::Description(d)]),
            None => obj.reset_property(gtk::AccessibleProperty::Description),
        }
    }
    if let Some(r) = &s.range {
        let before = last.and_then(|l| l.range.as_ref());
        if before.is_none_or(|b| (b.min, b.max) != (r.min, r.max)) {
            obj.update_property(&[Property::ValueMin(r.min), Property::ValueMax(r.max)]);
        }
        // The text raises no event.
        if before.is_none_or(|b| b.text != r.text) {
            match &r.text {
                Some(t) => obj.update_property(&[Property::ValueText(t)]),
                None => obj.reset_property(gtk::AccessibleProperty::ValueText),
            }
        }
        if !hold && *pushed_now != Some(r.now) {
            obj.update_property(&[Property::ValueNow(r.now)]);
            *pushed_now = Some(r.now);
        }
    }
    if let Some(c) = s.checked
        && last.is_none_or(|l| l.checked != s.checked)
    {
        let value = if c {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        };
        obj.update_state(&[State::Checked(value)]);
    }
    if let Some(selected) = s.selected
        && last.is_none_or(|l| l.selected != s.selected)
    {
        obj.update_state(&[State::Selected(Some(selected))]);
    }
    if last.is_none_or(|l| l.enabled != s.enabled) {
        obj.update_state(&[State::Disabled(!s.enabled)]);
    }
}

/// Forward moves of the seek bar up to this are playback, not a seek.
const PLAYBACK_STEP: f64 = 2.0;

/// Whether the seek bar of a playing video keeps the value it last gave GTK instead of the new one
/// in `s`; `before` is the value of the previous update (or, as the focus arrives, the value last
/// given) and `locus` tells that the screen reader is on the seek bar. Orca reads every value change of the control it is on, which for a playing video would be
/// every second: there the value is held (the text still follows) until it jumps, by a seek or a
/// step back.
fn holds_value(before: Option<f64>, s: &Spec, locus: bool) -> bool {
    let Some(r) = s.range.as_ref().filter(|_| s.ticking && locus) else {
        return false;
    };
    before.is_some_and(|b| (0.0..=PLAYBACK_STEP).contains(&(r.now - b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::about::{AboutPanel, Component};
    use crate::ui::model::BarView;
    use crate::ui::orient_sphere::OrientView;
    use crate::ui::settings::{Row, RowId, SettingsPanel};

    fn playing() -> Model {
        let mut m = Model {
            wanted: true,
            empty: false,
            ..Model::default()
        };
        m.bar.set_width(layout::bar_width(1280.0, false));
        m.bar.apply_view(&BarView {
            has_media: true,
            position: 83.0,
            duration: 600.0,
            paused: false,
            volume: 40.0,
            ..BarView::default()
        });
        m
    }

    fn now_of(s: &Spec) -> Option<f64> {
        s.range.as_ref().map(|r| r.now)
    }

    fn find(specs: &[Spec], key: Key) -> &Spec {
        specs
            .iter()
            .find(|s| s.key == key)
            .unwrap_or_else(|| panic!("{key:?} not exposed"))
    }

    #[test]
    fn nothing_is_exposed_without_a_file() {
        assert!(describe(&Model::default(), 1280.0, 720.0).is_empty());
    }

    #[test]
    fn bar_controls_have_the_windows_names_roles_and_values() {
        let mut m = playing();
        let specs = describe(&m, 1280.0, 720.0);
        let table: Vec<(WidgetId, Role, &str)> = vec![
            (WidgetId::Previous, Role::Button, strings::acc_previous()),
            (WidgetId::PlayPause, Role::Button, strings::acc_pause()),
            (WidgetId::Next, Role::Button, strings::acc_next()),
            (WidgetId::Elapsed, Role::Label, "Tempo trascorso: 01:23"),
            (WidgetId::Seek, Role::Slider, strings::acc_seek()),
            (WidgetId::Total, Role::Button, "Durata: 10:00"),
            (WidgetId::Mute, Role::Button, strings::acc_mute()),
            (WidgetId::Volume, Role::Slider, strings::acc_volume()),
            (WidgetId::Subtitles, Role::Button, strings::acc_subtitles()),
            (
                WidgetId::Fullscreen,
                Role::Button,
                strings::acc_fullscreen(),
            ),
        ];
        assert_eq!(
            specs.len(),
            table.len(),
            "the PiP buttons are not part of the full bar"
        );
        for (s, (id, role, name)) in specs.iter().zip(&table) {
            assert_eq!(
                (s.key, s.role, s.name.as_str(), s.parent),
                (Key::Bar(*id), *role, *name, None)
            );
        }
        let seek = find(&specs, Key::Bar(WidgetId::Seek))
            .range
            .clone()
            .unwrap();
        assert_eq!((seek.min, seek.max, seek.now), (0.0, 600.0, 83.0));
        assert_eq!(seek.text.as_deref(), Some("01:23 di 10:00"));
        let volume = find(&specs, Key::Bar(WidgetId::Volume))
            .range
            .clone()
            .unwrap();
        assert_eq!(
            (volume.min, volume.max, volume.now, volume.text),
            (0.0, 100.0, 40.0, None)
        );
        assert!(
            !find(&specs, Key::Bar(WidgetId::Elapsed)).focusable,
            "a plain label takes no focus"
        );
        assert!(
            !find(&specs, Key::Bar(WidgetId::Previous)).enabled,
            "no previous file"
        );

        // Paused, muted, full screen: the names say what a press does.
        m.bar.apply_view(&BarView {
            has_media: true,
            duration: 600.0,
            paused: true,
            muted: true,
            volume: 40.0,
            fullscreen: true,
            ..BarView::default()
        });
        let specs = describe(&m, 1280.0, 720.0);
        assert_eq!(
            find(&specs, Key::Bar(WidgetId::PlayPause)).name,
            strings::acc_play()
        );
        assert_eq!(
            find(&specs, Key::Bar(WidgetId::Mute)).name,
            strings::acc_unmute()
        );
        assert_eq!(
            find(&specs, Key::Bar(WidgetId::Fullscreen)).name,
            strings::acc_windowed()
        );
        assert_eq!(
            find(&specs, Key::Bar(WidgetId::Volume))
                .range
                .as_ref()
                .unwrap()
                .now,
            0.0,
            "muted reads 0"
        );
    }

    #[test]
    fn a_playing_seek_bar_holds_its_value_between_seeks() {
        let mut m = playing();
        m.bar.widget_mut(WidgetId::Seek).unwrap().focused = true;
        let first = describe(&m, 1280.0, 720.0);
        let seek = |specs: &[Spec]| find(specs, Key::Bar(WidgetId::Seek)).clone();
        let at = |m: &mut Model, position: f64, paused: bool| {
            m.bar.apply_view(&BarView {
                has_media: true,
                position,
                duration: 600.0,
                paused,
                volume: 40.0,
                ..BarView::default()
            });
            seek(&describe(m, 1280.0, 720.0))
        };
        let s0 = seek(&first);
        assert!(s0.ticking);
        assert_eq!(s0.range.as_ref().unwrap().now, 83.0);
        let s1 = at(&mut m, 84.4, false);
        assert_eq!(s1.range.as_ref().unwrap().now, 84.0, "whole seconds");
        assert!(
            holds_value(now_of(&s0), &s1, true),
            "playback goes on quietly"
        );
        assert!(
            !holds_value(now_of(&s0), &s1, false),
            "elsewhere it follows playback"
        );
        let s2 = at(&mut m, 89.4, false);
        assert!(
            !holds_value(now_of(&s1), &s2, true),
            "a 5 s seek is announced"
        );
        let s3 = at(&mut m, 80.0, false);
        assert!(!holds_value(now_of(&s2), &s3, true), "so is a step back");
        let s4 = at(&mut m, 81.2, true);
        assert!(
            !holds_value(now_of(&s3), &s4, true),
            "paused, every change is given"
        );
        assert!(!holds_value(None, &s4, true), "the first value is given");
        let volume = find(&describe(&m, 1280.0, 720.0), Key::Bar(WidgetId::Volume)).clone();
        assert!(
            !holds_value(now_of(&volume), &volume, true),
            "only the seek bar ticks"
        );
    }

    #[test]
    fn bounds_follow_the_drawn_bar() {
        let m = playing();
        let specs = describe(&m, 1280.0, 720.0);
        let bar = layout::bar_rect(1280.0, 720.0, 0.0, false);
        let play = m.bar.widget(WidgetId::PlayPause).unwrap().rect;
        let b = find(&specs, Key::Bar(WidgetId::PlayPause)).bounds;
        assert_eq!(
            (b.x, b.y, b.w, b.h),
            (bar.x + play.x, bar.y + play.y, play.w, play.h)
        );
    }

    #[test]
    fn the_focus_ring_is_the_focused_control_unless_a_panel_has_the_keyboard() {
        let mut m = playing();
        m.bar.widget_mut(WidgetId::Volume).unwrap().focused = true;
        let focused: Vec<Key> = describe(&m, 1280.0, 720.0)
            .iter()
            .filter(|s| s.focused)
            .map(|s| s.key)
            .collect();
        assert_eq!(focused, vec![Key::Bar(WidgetId::Volume)]);
        m.panel = Some(Panel::Settings(SettingsPanel::new(Vec::new(), 600.0)));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        assert!(!find(&specs, Key::Bar(WidgetId::Volume)).focused);
    }

    #[test]
    fn pip_bar_has_restore_play_and_close() {
        let mut m = playing();
        m.pip = true;
        m.bar.set_pip(true);
        let specs = describe(&m, 320.0, 180.0);
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        // In the order of the bar's widgets, as on Windows (and as Tab goes).
        assert_eq!(
            names,
            vec![
                strings::acc_pause(),
                strings::pip_restore(),
                strings::pip_close()
            ]
        );
        assert!(specs.iter().all(|s| s.role == Role::Button));
    }

    #[test]
    fn the_audio_window_names_its_title_details_and_player_controls() {
        let mut m = playing();
        m.audio = Some(super::super::layer::AudioView {
            compact: true,
            top: 47.0,
            title: "Song".into(),
            details: "Artist \u{b7} Album".into(),
            cover: None,
        });
        m.bar.set_audio(true);
        m.bar.set_width(layout::audio_bar_width(440.0, 160.0));
        let specs = describe(&m, 440.0, 207.0);
        let title = find(&specs, Key::AudioTitle);
        assert_eq!((title.role, title.name.as_str()), (Role::Label, "Song"));
        let details = find(&specs, Key::AudioDetails);
        assert_eq!(details.name, "Artist \u{b7} Album");
        // Below the header bar, left of the bar.
        let bar = m.bar_rect(440.0, 207.0);
        assert!(title.bounds.y >= 47.0 && details.bounds.bottom() <= bar.y);
        assert!(title.bounds.right() <= 440.0);
        assert!(
            specs
                .iter()
                .all(|s| s.key != Key::Bar(WidgetId::Fullscreen))
        );
        assert!(specs.iter().any(|s| s.key == Key::Bar(WidgetId::Volume)));
    }

    #[test]
    fn orient_sphere_is_a_reset_button_with_the_heading() {
        let mut m = playing();
        m.orient = Some(OrientView {
            yaw: -90.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 100.0,
        });
        let specs = describe(&m, 1280.0, 720.0);
        let c = find(&specs, Key::Orient);
        assert_eq!(
            (c.role, c.name.as_str()),
            (Role::Button, strings::reset_view())
        );
        assert_eq!(
            c.description.as_deref(),
            Some("Direzione 270\u{b0}, campo visivo 100\u{b0}")
        );
        let value = c.range.clone().unwrap();
        assert_eq!(
            (value.now, value.text.as_deref()),
            (270.0, Some("Direzione 270\u{b0}"))
        );
    }

    fn rows() -> Vec<Row> {
        vec![
            Row {
                id: RowId::AudioLanguage,
                label: "Lingua audio",
                hint: None,
                control: Control::Stepper {
                    options: vec!["Italiano".into(), "Inglese".into()],
                    selected: 1,
                },
            },
            Row {
                id: RowId::SubtitleMode,
                label: "Sottotitoli",
                hint: None,
                control: Control::Segmented {
                    options: vec!["Auto".into(), "Sempre".into(), "Mai".into()],
                    selected: 2,
                },
            },
            Row {
                id: RowId::RememberPosition,
                label: "Riprendi",
                hint: Some("Dal punto lasciato"),
                control: Control::Switch { on: true },
            },
        ]
    }

    #[test]
    fn settings_rows_mirror_the_windows_controls() {
        let mut m = Model::default();
        let mut p = SettingsPanel::new(rows(), 600.0);
        p.focus = Stop::Row(1);
        m.panel = Some(Panel::Settings(p));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        type Line<'a> = (Key, Option<Key>, Role, &'a str, Option<bool>, bool);
        let summary: Vec<Line> = specs
            .iter()
            .map(|s| {
                (
                    s.key,
                    s.parent,
                    s.role,
                    s.name.as_str(),
                    s.checked,
                    s.focused,
                )
            })
            .collect();
        let settings = Some(Key::Settings);
        assert_eq!(
            summary,
            vec![
                (
                    Key::Settings,
                    None,
                    Role::Group,
                    strings::settings_title(),
                    None,
                    false
                ),
                (
                    Key::SettingsClose,
                    settings,
                    Role::Button,
                    strings::settings_close(),
                    None,
                    false
                ),
                (
                    Key::Row(0),
                    settings,
                    Role::Button,
                    "Lingua audio",
                    None,
                    false
                ),
                (
                    Key::Row(1),
                    settings,
                    Role::Group,
                    "Sottotitoli",
                    None,
                    false
                ),
                (
                    Key::Segment(1, 0),
                    Some(Key::Row(1)),
                    Role::Radio,
                    "Auto",
                    Some(false),
                    false
                ),
                (
                    Key::Segment(1, 1),
                    Some(Key::Row(1)),
                    Role::Radio,
                    "Sempre",
                    Some(false),
                    false
                ),
                (
                    Key::Segment(1, 2),
                    Some(Key::Row(1)),
                    Role::Radio,
                    "Mai",
                    Some(true),
                    true
                ),
                (
                    Key::Row(2),
                    settings,
                    Role::CheckBox,
                    "Riprendi",
                    Some(true),
                    false
                ),
            ]
        );
        assert_eq!(
            find(&specs, Key::Row(0)).description.as_deref(),
            Some("Inglese")
        );
        assert_eq!(
            find(&specs, Key::Row(2)).description.as_deref(),
            Some("Dal punto lasciato")
        );
        let row = find(&specs, Key::Row(1)).bounds;
        let second = find(&specs, Key::Segment(1, 1)).bounds;
        assert!(
            second.x > 0.0 && second.y == 0.0 && second.w * 3.0 <= row.w + 0.5,
            "relative to the row"
        );

        // Closed (sliding out): nothing of it is exposed.
        m.panel_open = false;
        assert!(describe(&m, 1280.0, 720.0).is_empty());
    }

    #[test]
    fn an_action_row_is_a_button_that_says_its_value() {
        let mut m = Model::default();
        let row = Row {
            id: RowId::SpeechSpace,
            label: "Spazio",
            hint: None,
            control: Control::Action {
                value: "190 MB".into(),
                button: "Elimina",
            },
        };
        let mut p = SettingsPanel::new(vec![row], 600.0);
        p.focus = Stop::Row(0);
        m.panel = Some(Panel::Settings(p));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        let spec = find(&specs, Key::Row(0));
        assert_eq!((spec.role, spec.name.as_str()), (Role::Button, "Spazio"));
        assert_eq!(spec.description.as_deref(), Some("190 MB"));
        assert!(spec.focusable && spec.focused);
    }

    #[test]
    fn the_translation_rows_are_a_choice_and_a_button_with_their_values() {
        crate::strings::set_language(crate::strings::Lang::En);
        let all = crate::ui::settings::rows_for(&lanterna_core::Settings::default(), 0);
        let wanted = |id: RowId| all.iter().find(|r| r.id == id).cloned().unwrap();
        let mut m = Model::default();
        let mut p = SettingsPanel::new(
            vec![
                wanted(RowId::TranslationEngine),
                wanted(RowId::TranslationService),
            ],
            600.0,
        );
        p.focus = Stop::Row(1);
        m.panel = Some(Panel::Settings(p));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        // The engine: a group of two radio buttons, the chosen one checked.
        assert_eq!(find(&specs, Key::Segment(0, 0)).name, "On this PC");
        assert_eq!(find(&specs, Key::Segment(0, 1)).name, "Online service");
        assert_eq!(find(&specs, Key::Segment(0, 0)).checked, Some(true));
        assert_eq!(find(&specs, Key::Segment(0, 1)).checked, Some(false));
        // The service: a button named like the row, with what is set up as its description.
        let service = find(&specs, Key::Row(1));
        assert_eq!(
            (service.role, service.name.as_str()),
            (Role::Button, "Online translation service")
        );
        assert_eq!(service.description.as_deref(), Some("Not set up"));
        assert!(service.focusable && service.focused);
    }

    #[test]
    fn about_panel_lists_buttons_version_and_components() {
        let mut m = Model::default();
        let components = vec![Component {
            name: "mpv".into(),
            version: "0.40".into(),
            licence: "LGPL".into(),
        }];
        let mut a = AboutPanel::new(components, true, false, 600.0);
        a.focus = AboutPart::Licences;
        let version = format!("{} {}", strings::about_version(), a.version);
        m.panel = Some(Panel::About(a));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        let summary: Vec<(Key, Role, &str, bool)> = specs
            .iter()
            .map(|s| (s.key, s.role, s.name.as_str(), s.focused))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Key::About, Role::Group, strings::menu_about(), false),
                (Key::AboutClose, Role::Button, strings::about_close(), false),
                (Key::AboutVersion, Role::Label, version.as_str(), false),
                (
                    Key::AboutLicences,
                    Role::Button,
                    strings::about_open_licenses(),
                    true
                ),
                (Key::AboutItem(0), Role::Label, "mpv, 0.40, LGPL", false),
            ]
        );
    }

    #[test]
    fn shortcuts_panel_lists_the_close_button_then_headings_and_shortcuts() {
        strings::set_language(strings::Lang::En);
        let mut m = Model::default();
        let panel = ShortcutsPanel::new(700.0, 600.0, &|t: &str, _| t.len() as f32 * 7.0);
        let spoken = panel.items();
        m.panel = Some(Panel::Shortcuts(panel));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        assert_eq!(specs.len(), 2 + spoken.len());
        assert_eq!(
            (specs[0].key, specs[0].role, specs[0].name.as_str()),
            (Key::Shortcuts, Role::Group, strings::shortcuts_title())
        );
        assert_eq!(
            (specs[1].key, specs[1].role, specs[1].name.as_str()),
            (
                Key::ShortcutsClose,
                Role::Button,
                strings::shortcuts_close()
            )
        );
        assert_eq!(specs[2].name, "Playback");
        assert_eq!(specs[3].name, "Space or K: Play / pause");
        assert!(specs[2..].iter().all(|s| s.role == Role::Label));
    }

    #[test]
    fn playlist_panel_lists_the_close_button_the_list_and_its_rows() {
        strings::set_language(strings::Lang::En);
        let mut m = Model::default();
        let paths = (0..3)
            .map(|i| std::path::PathBuf::from(format!("/media/clip {i}.mp4")))
            .collect();
        let mut panel = PlaylistPanel::new(360.0, 400.0, paths, 1);
        panel.focus_part(PlaylistPart::File(2));
        m.panel = Some(Panel::Playlist(panel));
        m.panel_open = true;
        let specs = describe(&m, 1280.0, 720.0);
        let shape: Vec<_> = specs
            .iter()
            .map(|s| (s.key, s.role, s.name.as_str(), s.parent))
            .collect();
        assert_eq!(
            shape,
            [
                (Key::Playlist, Role::Group, "Playlist", None),
                (
                    Key::PlaylistClose,
                    Role::Button,
                    "Close playlist",
                    Some(Key::Playlist)
                ),
                (
                    Key::PlaylistList,
                    Role::List,
                    "Playlist",
                    Some(Key::Playlist)
                ),
                (
                    Key::PlaylistItem(0),
                    Role::ListItem,
                    "clip 0.mp4",
                    Some(Key::PlaylistList)
                ),
                (
                    Key::PlaylistItem(1),
                    Role::ListItem,
                    "clip 1.mp4",
                    Some(Key::PlaylistList)
                ),
                (
                    Key::PlaylistItem(2),
                    Role::ListItem,
                    "clip 2.mp4",
                    Some(Key::PlaylistList)
                ),
            ]
        );
        let selected: Vec<_> = specs.iter().map(|s| s.selected).collect();
        assert_eq!(selected[3..], [Some(false), Some(true), Some(false)]);
        let focused: Vec<_> = specs.iter().filter(|s| s.focused).map(|s| s.key).collect();
        assert_eq!(focused, [Key::PlaylistItem(2)]);
        assert!(specs[3..].iter().all(|s| s.focusable));
    }
}
