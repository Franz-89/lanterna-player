//! The tree of accessible objects: one per spec, updated with only what changed.

use super::*;

// ---------------------------------------------------------------------------- the tree

pub(super) struct Entry {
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

pub(super) fn round(r: Rect) -> (i32, i32, i32, i32) {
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
            let (f, key) = (self.on_value.clone(), spec.key);
            *node.imp().core.on_set.borrow_mut() = Some(Rc::new(move |v| f(key, v)));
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

        // Playlist rows that scrolled away and failed files of a list that is gone are not kept: with
        // thousands of files the hidden objects would pile up for the life of the window.
        self.nodes.retain(|(key, role), e| {
            let listed = matches!(
                key,
                Key::PlaylistItem(_)
                    | Key::ConvertPart(ConvertPart::Failure(_))
                    | Key::TranscriptLine(_)
            );
            e.exposed || !listed || wanted.contains(&(*key, *role))
        });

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
pub(super) fn push(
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
pub(super) const PLAYBACK_STEP: f64 = 2.0;

/// Whether the seek bar of a playing video keeps the value it last gave GTK instead of the new one
/// in `s`; `before` is the value of the previous update (or, as the focus arrives, the value last
/// given) and `locus` tells that the screen reader is on the seek bar. Orca reads every value change of the control it is on, which for a playing video would be
/// every second: there the value is held (the text still follows) until it jumps, by a seek or a
/// step back.
pub(super) fn holds_value(before: Option<f64>, s: &Spec, locus: bool) -> bool {
    let Some(r) = s.range.as_ref().filter(|_| s.ticking && locus) else {
        return false;
    };
    before.is_some_and(|b| (0.0..=PLAYBACK_STEP).contains(&(r.now - b)))
}
