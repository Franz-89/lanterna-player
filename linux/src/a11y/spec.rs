//! What the screen reader is told: the names, roles, values and positions of the controls, as plain data (no GTK).

use super::*;
use crate::input::text_of;
use crate::panels::gear::GearRowKind;
use crate::transcript::ui::{DESCRIBED_MARGIN, TranscriptView, message_text};
use lanterna_core::common::time_format::format_clock;
use lanterna_core::input::Platform;
use lanterna_core::menu::ItemKind;
use lanterna_core::panels::transcript::Part as TranscriptPart;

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
    Gear,
    GearBack,
    /// Row `.0` of the gear panel.
    GearItem(usize),
    /// The panel that converts files.
    Convert,
    /// Its list of failed files.
    ConvertList,
    /// A text of it.
    ConvertBlock(BlockId),
    /// A part of it.
    ConvertPart(ConvertPart),
    /// The panel of the photo editor.
    EditPane,
    /// A part of it; `PartId::CropFrame` is the frame over the picture.
    EditPart(PartId),
    /// The transcript panel under the compact player.
    Transcript,
    TranscriptList,
    /// Line `.0` of the transcript.
    TranscriptLine(usize),
    TranscriptMessage,
    TranscriptButton(TranscriptPart),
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
    /// On/off switch of the settings (Toggle; a switch for Orca).
    Switch,
    /// RadioButton (SelectionItem).
    Radio,
    /// Group and Pane.
    Group,
    /// List.
    List,
    /// ListItem (SelectionItem).
    ListItem,
    /// TabItem (SelectionItem).
    Tab,
    /// ProgressBar (RangeValue, read only).
    Progress,
}

impl Role {
    pub(crate) fn gtk(self) -> gtk::AccessibleRole {
        match self {
            Role::Button => gtk::AccessibleRole::Button,
            Role::Slider => gtk::AccessibleRole::Slider,
            Role::Label => gtk::AccessibleRole::Label,
            Role::Switch => gtk::AccessibleRole::Switch,
            Role::Radio => gtk::AccessibleRole::Radio,
            Role::Group => gtk::AccessibleRole::Group,
            Role::List => gtk::AccessibleRole::List,
            Role::ListItem => gtk::AccessibleRole::ListItem,
            Role::Tab => gtk::AccessibleRole::Tab,
            Role::Progress => gtk::AccessibleRole::ProgressBar,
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
    pub(super) fn new(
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

    /// A button the keyboard can reach; `focused` when it has the keyboard focus.
    pub(super) fn button(
        key: Key,
        parent: Option<Key>,
        name: impl Into<String>,
        bounds: Rect,
        focused: bool,
    ) -> Spec {
        let mut s = Spec::new(key, parent, Role::Button, name, bounds);
        s.focusable = true;
        s.focused = focused;
        s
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
        for widget in &m.bar.a11y_widgets() {
            out.push(bar_spec(m, widget, bar, panel.is_some()));
        }
        if let Some(view) = m.orient {
            let r = orient_sphere::rect(layout::content_width(w, m.reserve_t()), m.panel_top);
            let heading = lanterna_core::video360::look::heading_degrees(f64::from(view.yaw));
            let fov = lanterna_core::video360::look::fov_degrees(f64::from(view.fov));
            let mut s = Spec::new(Key::Orient, None, Role::Button, i18n::reset_view(), r);
            // Windows: the heading is the value, heading and field of view the help text.
            s.range = Some(Range {
                min: 0.0,
                max: 359.0,
                now: f64::from(heading),
                text: Some(i18n::heading(heading)),
            });
            s.description = Some(i18n::compass_help(heading, fov));
            out.push(s);
        }
    }
    // The transcript is under no panel: one that is open covers it.
    if panel.is_none()
        && let Some(view) = &m.transcript
        && let Some(area) = m.transcript_area(w, h)
    {
        transcript_specs(view, area, &mut out);
    }
    let at = m.panel_rect(w, h);
    match panel {
        Some(Panel::Settings(s)) => settings_specs(s, at, &mut out),
        Some(Panel::About(a)) => about_specs(a, at, &mut out),
        Some(Panel::Shortcuts(s)) => shortcuts_specs(s, at, &mut out),
        Some(Panel::Playlist(l)) => playlist_specs(l, at, &mut out),
        Some(Panel::Gear(g)) => gear_specs(g, at, &mut out),
        Some(Panel::Edit(e)) => edit::edit_specs(e, at, &mut out),
        Some(Panel::Convert(c)) => convert::convert_specs(c, at, &mut out),
        None => {}
    }
    out
}

fn bar_name(m: &Model, w: &Widget) -> String {
    let name = m.bar.view.facts.name(w.id, Platform::Linux).map(text_of);
    match (name, &w.kind) {
        (Some(name), Kind::Label { text, .. }) => i18n::accessibility_time(name, text),
        (Some(name), _) => name.to_string(),
        (None, Kind::Prompt(Some(prompt))) => prompt.label.clone(),
        (None, _) => String::new(),
    }
}

pub(super) fn bar_spec(m: &Model, w: &Widget, bar: Rect, panel_open: bool) -> Spec {
    let role = match &w.kind {
        Kind::Slider(_) => Role::Slider,
        Kind::Label { .. } if !w.clickable => Role::Label,
        _ => Role::Button,
    };
    let at = Rect::new(bar.x + w.rect.x, bar.y + w.rect.y, w.rect.w, w.rect.h);
    // The slideshow is a switch: on while it runs. The information button is one too: on while
    // its panel is open, and the motion one while the clip plays.
    let toggle = w.id.is_toggle() && w.id != WidgetId::Subtitles;
    let role = if toggle { Role::Switch } else { role };
    let mut s = Spec::new(Key::Bar(w.id), None, role, bar_name(m, w), at);
    if toggle {
        s.checked = Some(w.active);
    }
    s.enabled = w.enabled;
    s.focusable = w.is_interactive();
    // The receiver sets the volume: the speaker and the slider are off, and say why.
    // A mute that is on can still be turned off.
    let locked = match w.id {
        WidgetId::Volume => m.bar.view.passthrough,
        WidgetId::Mute => m.bar.view.passthrough && !m.bar.view.facts.muted,
        _ => false,
    };
    if locked {
        s.enabled = false;
        s.description = Some(i18n::text(i18n::Key::VolumePassthrough).to_owned());
    }
    // The open panel has the keyboard; the ring of the bar is gone then.
    s.focused = w.focused && !panel_open;
    let v = &m.bar.view;
    if let Kind::Prompt(Some(prompt)) = &w.kind {
        s.description = prompt.help().map(str::to_owned);
    }
    s.range = match w.id {
        WidgetId::Seek => {
            s.ticking = v.facts.has_media && !v.facts.paused;
            let max = v.duration.max(0.0);
            // Whole seconds, like the text: the value then changes once a second while the
            // video plays, not on every frame.
            let now = v.position.clamp(0.0, max).floor();
            Some(Range {
                min: 0.0,
                max,
                now,
                text: Some(i18n::seek_value(&fmt_time(now), &fmt_time(max))),
            })
        }
        WidgetId::Volume => {
            let now = if v.facts.muted {
                0.0
            } else {
                v.volume
                    .clamp(0.0, lanterna_core::volume_limit(v.facts.casting))
            };
            // No text: Orca already says the number as a percentage.
            Some(Range {
                min: 0.0,
                max: lanterna_core::volume_limit(v.facts.casting),
                now,
                text: None,
            })
        }
        _ => None,
    };
    s
}

pub(super) fn settings_specs(p: &SettingsPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::Settings,
        None,
        Role::Group,
        text_of(p.kind.title()),
        at,
    ));
    let parent = Some(Key::Settings);
    out.push(Spec::button(
        Key::SettingsClose,
        parent,
        i18n::settings_close(),
        SettingsPanel::close_rect(),
        p.focus == Stop::Close,
    ));
    for (i, row) in p.rows().iter().enumerate() {
        let control = p.control_rect(i);
        let focused = p.focus == Stop::Row(i);
        let mut s = Spec::new(Key::Row(i), parent, Role::Group, row.label, control);
        s.focusable = !row.is_info();
        match &row.control {
            Control::Info { value } => {
                // Read-only: the label with the value as its description. The QR code has no
                // value: it is described by the link it holds, from the link row.
                s.description = Some(if row.id == RowId::RemoteQr {
                    p.rows()
                        .iter()
                        .find(|r| r.id == RowId::RemoteAddress)
                        .and_then(|r| r.detail.clone())
                        .unwrap_or_default()
                } else {
                    value.clone()
                });
            }
            Control::Switch { on } => {
                s.role = Role::Switch;
                s.checked = Some(*on);
                s.description = row.hint_text().map(str::to_string);
                s.focused = focused;
            }
            Control::Stepper { .. } => {
                // Windows: a button that moves to the next choice, the choice as its value.
                s.role = Role::Button;
                s.description = Some(row.selected_label(&text_of));
                s.focused = focused;
            }
            Control::Action { value, .. } => {
                // A button: its text is the label of the row, the value follows as its description.
                s.role = Role::Button;
                s.enabled = !row.is_disabled(0);
                // The phone remote's rows say their content (the link, the phones) under the button.
                s.description = Some(if value.is_empty() {
                    row.detail.clone().unwrap_or_default()
                } else {
                    value.clone()
                });
                s.focused = focused;
            }
            // The choices follow as nodes of their own; the row says what they are for.
            Control::Segmented { .. } => {
                s.description = row.hint_text().map(str::to_string);
            }
        }
        out.push(s);
        if let Control::Segmented {
            options, selected, ..
        } = &row.control
        {
            for (j, option) in options.iter().enumerate() {
                let r = p.segment_rect(i, j).unwrap_or(control);
                let mut c = Spec::new(
                    Key::Segment(i, j),
                    Some(Key::Row(i)),
                    Role::Radio,
                    option.clone(),
                    Rect::new(r.x - control.x, r.y - control.y, r.w, r.h),
                );
                // A choice that cannot be made now is off and never selected or focused.
                let off = row.is_disabled(j);
                c.enabled = !off;
                c.checked = Some(!off && *selected == j);
                c.focusable = !off;
                // The keyboard is on the row; the choice it changes is the one that has the focus.
                c.focused = !off && focused && *selected == j;
                out.push(c);
            }
        }
    }
}

pub(super) fn about_specs(a: &AboutPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::About,
        None,
        Role::Group,
        i18n::menu_about(),
        at,
    ));
    let parent = Some(Key::About);
    let button = |key: Key, part: AboutPart, name: &str| {
        a.part_rect(part)
            .map(|r| Spec::button(key, parent, name, r, a.focus == part))
    };
    out.extend(button(
        Key::AboutClose,
        AboutPart::Close,
        i18n::about_close(),
    ));
    out.push(Spec::new(
        Key::AboutVersion,
        parent,
        Role::Label,
        format!("{} {}", i18n::about_version(), a.version),
        a.version_rect(),
    ));
    if a.has_licences {
        out.extend(button(
            Key::AboutLicences,
            AboutPart::Licences,
            i18n::about_open_licenses(),
        ));
    }
    if a.has_notices {
        out.extend(button(
            Key::AboutNotices,
            AboutPart::Notices,
            i18n::about_open_notices(),
        ));
    }
    for (n, text) in a.item_texts(&text_of).into_iter().enumerate() {
        out.push(Spec::new(
            Key::AboutItem(n),
            parent,
            Role::Label,
            text,
            a.item_rect(n),
        ));
    }
}

pub(super) fn shortcuts_specs(s: &ShortcutsPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::Shortcuts,
        None,
        Role::Group,
        i18n::shortcuts_title(),
        at,
    ));
    let parent = Some(Key::Shortcuts);
    out.push(Spec::button(
        Key::ShortcutsClose,
        parent,
        i18n::shortcuts_close(),
        s.close_rect(),
        s.focus_visible,
    ));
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

/// Rows described beyond the visible ones on each side of the playlist.
const DESCRIBED_ROW_MARGIN: usize = 10;

pub(super) fn playlist_specs(l: &PlaylistPanel, at: Rect, out: &mut Vec<Spec>) {
    let title = i18n::text(i18n::Key::PlaylistTitle);
    out.push(Spec::new(Key::Playlist, None, Role::Group, title, at));
    let parent = Some(Key::Playlist);
    out.push(Spec::button(
        Key::PlaylistClose,
        parent,
        i18n::text(i18n::Key::PlaylistClose),
        l.close_rect(),
        l.focus_visible && l.focus == PlaylistPart::Close,
    ));
    out.push(Spec::new(
        Key::PlaylistList,
        parent,
        Role::List,
        title,
        l.list_rect(),
    ));
    let list = l.list_rect();
    for index in l.described_rows(DESCRIBED_ROW_MARGIN) {
        let name = &l.names()[index];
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

/// The transcript panel: the lines as a list (those in sight and around, the playing one
/// selected), the message of the panel as text and then its buttons.
pub(super) fn transcript_specs(view: &TranscriptView, at: Rect, out: &mut Vec<Spec>) {
    let model = &view.model;
    let title = i18n::text_named("transcript").unwrap_or_default();
    out.push(Spec::new(Key::Transcript, None, Role::Group, title, at));
    let parent = Some(Key::Transcript);
    let focused = |part| model.focus_visible && model.focus == part;
    if !model.is_empty() {
        let list = model.list_rect();
        out.push(Spec::new(
            Key::TranscriptList,
            parent,
            Role::List,
            title,
            list,
        ));
        for index in model.described_lines(DESCRIBED_MARGIN) {
            let Some(line) = model.line(index) else {
                continue;
            };
            let time = format_clock(line.start);
            let translation = line
                .translation
                .as_ref()
                .filter(|_| model.translations_shown());
            let name = match translation {
                Some(translation) => format!("{time} {}\n{translation}", line.text),
                None => format!("{time} {}", line.text),
            };
            // Relative to the list; a line scrolled out of it keeps no place.
            let bounds = model
                .part_rect(TranscriptPart::Line(index))
                .map_or_else(Rect::default, |r| {
                    Rect::new(r.x - list.x, r.y - list.y, r.w, r.h)
                });
            let mut item = Spec::new(
                Key::TranscriptLine(index),
                Some(Key::TranscriptList),
                Role::ListItem,
                name,
                bounds,
            );
            item.focusable = true;
            item.focused = focused(TranscriptPart::Line(index));
            item.selected = Some(model.current() == Some(index));
            out.push(item);
        }
    }
    if let Some((message, r)) = model.message() {
        out.push(Spec::new(
            Key::TranscriptMessage,
            parent,
            Role::Label,
            message_text(message),
            r,
        ));
    }
    for part in model.buttons() {
        let Some(((_, name), r)) = view.button_texts(part).zip(model.part_rect(part)) else {
            continue;
        };
        let key = Key::TranscriptButton(part);
        let mut button = Spec::button(key, parent, name, r, focused(part));
        button.enabled = model.enabled(part);
        button.focusable = button.enabled;
        button.description = view.why_off(part).map(str::to_string);
        if part == TranscriptPart::ShowTranslations {
            button.role = Role::Switch;
            button.checked = Some(model.translations_shown());
        }
        out.push(button);
    }
}

/// The gear panel: a group named like the settings, a Back button on the sub-pages (the page title
/// as its description) and one child per row. A radio row is checked or not; a row that opens a
/// page is a button with the current choice as its description.
pub(super) fn gear_specs(g: &GearPanel, at: Rect, out: &mut Vec<Spec>) {
    out.push(Spec::new(
        Key::Gear,
        None,
        Role::Group,
        i18n::settings_title(),
        at,
    ));
    let parent = Some(Key::Gear);
    if let Some(back) = g.back_rect() {
        let mut s = Spec::button(
            Key::GearBack,
            parent,
            i18n::text(i18n::Key::GearBack),
            back,
            g.focus_visible && g.focus == GearStop::Back,
        );
        s.description = g.title.clone();
        out.push(s);
    }
    for (i, item) in g
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| !it.is_divider())
    {
        // A row scrolled out of the viewport keeps an empty place.
        let bounds = g.visible_item_rect(i).unwrap_or_default();
        let mut s = Spec::new(
            Key::GearItem(i),
            parent,
            Role::Button,
            item.label.as_str(),
            bounds,
        );
        s.enabled = item.enabled;
        s.focusable = item.enabled;
        s.focused = item.enabled && g.focus_visible && g.focus == GearStop::Item(i);
        match item.checked() {
            // A layer of a model is a switch; a choice among others is a radio button.
            Some(checked) => {
                let switch = matches!(
                    item.kind,
                    GearRowKind::Action {
                        kind: ItemKind::Check,
                        ..
                    }
                );
                s.role = if switch { Role::Switch } else { Role::Radio };
                s.checked = Some(checked);
            }
            None => s.description = item.value().map(str::to_string),
        }
        out.push(s);
    }
}
